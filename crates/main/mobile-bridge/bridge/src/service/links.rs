//! The sessions with the paired phones, and the answers that go back.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Waker};
use std::time::Duration;

use futures_util::FutureExt;
use kangentic_mobile_bridge_relay::report::{BridgeReport, Failure};
use kangentic_protocol::capabilities::verbs::{CapabilitySet, CapabilityVerb};
use kangentic_protocol::crypto::slot::derive_session_slot_id;
use kangentic_protocol::transport::TransportState;
use kangentic_protocol::wire::messages::BridgeMessage;
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::{MobileBridgeTransportState, MobileDeviceConnectionState};
use kangentic_workflows::agent::agent_app::Background;
use tokio::task::yield_now;

use super::{BridgeNotice, MobileBridge, subscription_prefix};
use crate::capability_router::{CapabilityRequest, not_granted};
use crate::identity::BridgeIdentity;
use crate::request_spans::BlockWatch;
use crate::roster_store::PairedRosterDevice;
use crate::session::bridge_session::{
    BridgeSession, BridgeSessionParts, RekeyHoldReleaseReason, ResumeOutcome, SendError,
    SessionEvent, response_too_large_refusal,
};

/// A connection that comes and goes several times in this time is told of once.
const RELAY_STATE_WINDOW: Duration = Duration::from_millis(500);
/// How often at most a phone's broken frames get a line in the log.
const FRAME_REJECTED_LOG_WINDOW_MS: f64 = 10_000.0;
/// From here on an answer gets a line in the log that says where its time went.
const SLOW_REQUEST: Duration = Duration::from_millis(750);

/// The start of a phone's id, which is what the log names it by.
fn label_of(device_id: &str) -> &str {
    first_units(device_id, 8)
}

/// Runs work nobody waits for. What comes before its first wait happens now.
fn detach(background: &dyn Background, work: impl Future<Output = ()> + 'static) {
    let mut work = work.boxed_local();
    let mut now = Context::from_waker(Waker::noop());
    // Whoever runs it polls it again, which is when its first wait learns whom to wake.
    if work.poll_unpin(&mut now).is_pending() {
        background.spawn(work);
    }
}

/// `Math.round`: a half goes up.
fn whole_milliseconds(time: Duration) -> u128 {
    (time.as_micros() + 500) / 1000
}

/// What the log says of one phone, and when it last did.
struct LinkLog {
    label: String,
    shown: Cell<MobileDeviceConnectionState>,
    /// A date, as the original has it.
    frames_rejected_at: Cell<Option<f64>>,
    frames_left_out: Cell<u32>,
}

/// A request, as the log names it and with what is measured of it.
struct RequestWatch {
    request_id: String,
    verb: CapabilityVerb,
    /// `read-stream/subscribe r1 from 1a2b3c4d`
    described: String,
    received_at: Duration,
    blocks: BlockWatch,
}

impl MobileBridge {
    /// Opens and ends sessions until they are the ones of the paired phones. A call while this runs makes it run
    /// once more.
    pub(super) fn sync_sessions(&self) {
        if self.is_syncing.get() {
            self.sync_again.set(true);
            return;
        }
        if self.attached.borrow().is_none() {
            return;
        }
        self.is_syncing.set(true);
        let this = self.this.clone();
        self.parts.background.spawn(
            async move {
                loop {
                    let Some(bridge) = this.upgrade() else { return };
                    bridge.when_storage_ready().await;
                    bridge.sync_sessions_now();
                    if !bridge.sync_again.replace(false) {
                        bridge.is_syncing.set(false);
                        return;
                    }
                }
            }
            .boxed_local(),
        );
    }

    fn sync_sessions_now(&self) {
        if self.is_disposed.get() {
            return;
        }
        let is_on = self.config.borrow().enabled && self.is_storage_secure.get();
        let Some(identity) = self.identity().filter(|_| is_on) else {
            self.dispose_all_sessions();
            return;
        };
        let roster = self.parts.roster.load(&identity);
        let open: Vec<String> = self.sessions.borrow().keys().cloned().collect();
        for device_id in open {
            if roster.find(&device_id).is_none() {
                self.dispose_session(&device_id);
            }
        }
        for device in &roster.devices {
            let is_open = self.sessions.borrow().contains_key(device.device_id());
            if !is_open {
                self.open_session(&identity, device);
            }
        }
    }

    fn open_session(&self, identity: &BridgeIdentity, paired: &PairedRosterDevice) {
        let device = paired.device();
        let label = label_of(&device.device_id);
        let own_key = &identity.static_key_pair.public_key;
        let slot_id = derive_session_slot_id(own_key, &device.static_public_key);
        let relay_url = self.config.borrow().relay_url.clone();
        let transport = self.parts.relay.transport(&relay_url, &slot_id, label);

        let log = LinkLog {
            label: label.to_owned(),
            // Every session begins with this one.
            shown: Cell::new(MobileDeviceConnectionState::Idle),
            frames_rejected_at: Cell::default(),
            frames_left_out: Cell::default(),
        };
        let log = Rc::new(log);
        let (this, own_log) = (self.this.clone(), Rc::clone(&log));
        let session = BridgeSession::new(BridgeSessionParts {
            device_id: device.device_id.clone(),
            static_key_pair: identity.static_key_pair.clone(),
            remote_static_public_key: device.static_public_key,
            capabilities: CapabilitySet::from_names(&device.capabilities),
            transport: Arc::clone(&transport),
            on_event: Rc::new(move |session, event| {
                if let Some(bridge) = this.upgrade() {
                    bridge.on_session_event(session, &own_log, event);
                }
            }),
            timers: Rc::clone(&self.parts.timers),
            background: Rc::clone(&self.parts.background),
            random: Arc::clone(&self.parts.random),
            reports: Arc::clone(&self.parts.reports),
        });
        log.shown.set(session.connection_state());
        self.note_connection_change(&device.device_id);
        session.start();
        self.sessions
            .borrow_mut()
            .insert(device.device_id.clone(), Rc::clone(&session));
        self.parts.usage.bridge_used();
        let phone_reports = Rc::clone(&self.parts.phone_reports);
        detach(&*self.parts.background, async move {
            if let Err(error) = transport.connect().await {
                // A dial that failed at once is told of after what goes on now, as a rejected promise is.
                yield_now().await;
                phone_reports.failed(&*error, &[("stage", "roster_dial")]);
            }
        });
        session.catch_up();
    }

    fn note_connection_change(&self, device_id: &str) {
        let now = self.stamp();
        self.connection_since
            .borrow_mut()
            .insert(device_id.to_owned(), now);
    }

    fn on_session_event(&self, session: &Rc<BridgeSession>, log: &LinkLog, event: SessionEvent) {
        let label = &log.label;
        match event {
            SessionEvent::Message(BridgeMessage::CapabilityRequest {
                request_id,
                verb,
                payload,
            }) => {
                let request = CapabilityRequest {
                    request_id,
                    verb,
                    payload,
                };
                self.answer(session, request);
            }
            SessionEvent::Message(_) => {}
            SessionEvent::UnsupportedVerb { verb, .. } => tracing::warn!(
                "[mobile-bridge] Device {label} sent verb \"{verb}\", which this desktop does not support - refused"
            ),
            SessionEvent::RemoteClosed => self.on_unpaired_by_phone(session),
            SessionEvent::PeerAbsent => self.end_subscriptions(session.device_id()),
            SessionEvent::TransportState(_) => self.plan_relay_state_notice(),
            SessionEvent::ConnectionState => self.on_connection_state(session, log),
            SessionEvent::Established => {
                tracing::info!("[mobile-bridge] device {label} handshake established");
            }
            SessionEvent::RekeyHoldReleased {
                frames,
                held_ms,
                reason,
            } => {
                let released = reason.as_str();
                let line = format!(
                    "[mobile-bridge] device {label} rekey held {frames} frame(s) for {held_ms} ms, released ({released})"
                );
                match reason {
                    RekeyHoldReleaseReason::Established | RekeyHoldReleaseReason::Dispose => {
                        tracing::info!("{line}");
                    }
                    _ => tracing::warn!("{line}"),
                }
            }
            SessionEvent::HandshakeFailed(error) => {
                tracing::warn!("[mobile-bridge] device {label} handshake failed: {error}");
            }
            SessionEvent::ForcedRedial(reason) => {
                let why = reason.description();
                tracing::warn!("[mobile-bridge] device {label} forcing a redial: {why}");
                let is_counted = self.counted_redials.borrow().contains(&reason);
                if !is_counted {
                    self.counted_redials.borrow_mut().push(reason);
                    self.parts.usage.forced_redial(reason);
                }
            }
            SessionEvent::FrameRejected(error) => self.log_rejected_frame(log, &error),
        }
    }

    /// The phone said goodbye. The session is in the middle of telling so, and ends after that.
    fn on_unpaired_by_phone(&self, session: &Rc<BridgeSession>) {
        self.end_subscriptions(session.device_id());
        let gone = Rc::downgrade(session);
        self.soon(move |bridge| {
            let Some(gone) = gone.upgrade() else { return };
            let held = bridge.sessions.borrow().get(gone.device_id()).cloned();
            // Another session can have taken its place meanwhile.
            if held.is_some_and(|held| Rc::ptr_eq(&held, &gone))
                && let Err(error) = bridge.drop_device(gone.device_id())
            {
                tracing::warn!(%error, "[mobile-bridge] could not unpair a phone that said goodbye");
            }
        });
    }

    fn on_connection_state(&self, session: &BridgeSession, log: &LinkLog) {
        self.plan_relay_state_notice();
        let next = session.connection_state();
        let before = log.shown.replace(next);
        if next == before {
            return;
        }
        self.note_connection_change(session.device_id());
        let (label, transport) = (&log.label, session.transport_state().as_str());
        let line = format!(
            "[mobile-bridge] device {label} {} -> {} (transport {transport})",
            before.as_str(),
            next.as_str()
        );
        match next {
            MobileDeviceConnectionState::Offline
            | MobileDeviceConnectionState::Reconnecting
            | MobileDeviceConnectionState::Closed => tracing::warn!("{line}"),
            _ => tracing::info!("{line}"),
        }
    }

    fn log_rejected_frame(&self, log: &LinkLog, error: &str) {
        let now = self.parts.timers.now_ms();
        let last = log.frames_rejected_at.get();
        if last.is_some_and(|last| now - last < FRAME_REJECTED_LOG_WINDOW_MS) {
            log.frames_left_out.set(log.frames_left_out.get() + 1);
            return;
        }
        log.frames_rejected_at.set(Some(now));
        let suffix = match log.frames_left_out.take() {
            0 => String::new(),
            count => format!(" ({count} more since the previous line)"),
        };
        let label = &log.label;
        tracing::warn!("[mobile-bridge] device {label} rejected a frame: {error}{suffix}");
    }

    fn answer(&self, session: &Rc<BridgeSession>, request: CapabilityRequest) {
        let action = request
            .payload
            .get("action")
            .and_then(|action| action.as_str());
        let action = action.map_or_else(String::new, |action| format!("/{action}"));
        let watch = RequestWatch {
            described: format!(
                "{}{action} {} from {}",
                request.verb.as_str(),
                request.request_id,
                label_of(session.device_id())
            ),
            request_id: request.request_id.clone(),
            verb: request.verb,
            received_at: self.parts.app_clock.elapsed(),
            blocks: self.block_probe.start(),
        };
        let (this, router) = (self.this.clone(), Rc::clone(&self.router));
        let session = Rc::clone(session);
        detach(&*self.parts.background, async move {
            let response = router.dispatch(request, &session).await;
            if let Some(bridge) = this.upgrade() {
                let response = bridge.unless_narrowed(&session, &watch, response);
                bridge.send_response(&session, watch, &response);
            }
        });
    }

    /// `withdrawFeedOpenedAfterNarrowing`: the phone may have lost the verb while its request ran. Then what the
    /// request opened ends again.
    fn unless_narrowed(
        &self,
        session: &BridgeSession,
        watch: &RequestWatch,
        response: BridgeMessage,
    ) -> BridgeMessage {
        let verb = watch.verb;
        if session.capabilities().contains(verb) || subscription_prefix(verb).is_none() {
            return response;
        }
        self.close_subscriptions_of(session.device_id(), &[verb]);
        not_granted(verb).into_response(watch.request_id.clone())
    }

    fn send_response(
        &self,
        session: &BridgeSession,
        watch: RequestWatch,
        response: &BridgeMessage,
    ) {
        let clock = &self.parts.app_clock;
        let handled_at = clock.elapsed();
        let RequestWatch {
            request_id,
            verb,
            described,
            received_at,
            blocks,
        } = watch;
        let sent = session.send_message(response);
        if let Err(SendError::Encode(error)) = &sent {
            let mut report = BridgeReport::at(
                "response_encode",
                Failure::named("MessageEncodeError", &error.to_string()),
            );
            report.tags.push(("verb", verb.as_str().to_owned()));
            self.parts.reports.report(report);
            tracing::warn!(
                "[mobile-bridge] response to {described} not sent: {error}; answered with a refusal"
            );
            // The phone went meanwhile. It asks again when it is back.
            let _ = session.send_message(&response_too_large_refusal(&request_id));
        }
        let sent_at = clock.elapsed();
        let spans = self.attached().map_or_else(Vec::new, |attached| {
            attached.app.spans.take(session.device_id(), &request_id)
        });
        let longest_block = blocks.stop();
        if sent_at.saturating_sub(received_at) < SLOW_REQUEST {
            return;
        }
        let handling = whole_milliseconds(handled_at.saturating_sub(received_at));
        let sending = whole_milliseconds(sent_at.saturating_sub(handled_at));
        let mut parts = vec![format!("handler {handling} ms")];
        parts.extend(spans);
        parts.push(format!("send {sending} ms"));
        if let Ok(length) = sent {
            parts.push(format!("{} kB frame", (length + 512) / 1024));
        }
        let buffered = session.transport_buffered_bytes();
        if buffered > 0 {
            parts.push(format!("{} kB still buffered", buffered.div_ceil(1024)));
        }
        parts.push(format!("longest main-loop block {longest_block} ms"));
        tracing::warn!(
            "[mobile-bridge] slow request {described}: {}",
            parts.join(", ")
        );
    }

    fn all_sessions(&self) -> Vec<Rc<BridgeSession>> {
        self.sessions.borrow().values().cloned().collect()
    }

    /// The computer woke up, so every connection is looked at.
    pub fn resume_all_sessions(&self, reason: &str) {
        let sessions = self.all_sessions();
        if sessions.is_empty() {
            return;
        }
        let outcomes: Vec<ResumeOutcome> = sessions
            .iter()
            .map(|session| session.resume_from_sleep(reason))
            .collect();
        let count = |wanted| {
            outcomes
                .iter()
                .filter(|outcome| **outcome == wanted)
                .count()
        };
        tracing::info!(
            "[mobile-bridge] {reason}: redialed {}, probed {}, skipped {} of {} device session(s)",
            count(ResumeOutcome::Redialed),
            count(ResumeOutcome::Probed),
            count(ResumeOutcome::Skipped),
            outcomes.len()
        );
    }

    /// Asks every phone whether it is there.
    pub fn probe_all_presence(&self, reason: &str) {
        let sessions = self.all_sessions();
        let probed = sessions
            .iter()
            .filter(|session| session.probe_presence_now())
            .count();
        if probed > 0 {
            let all = sessions.len();
            tracing::info!("[mobile-bridge] {reason}: probed {probed} of {all} device session(s)");
        }
    }

    /// The best link any phone has.
    pub(super) fn relay_state(&self) -> MobileBridgeTransportState {
        const BEST_FIRST: [(TransportState, MobileBridgeTransportState); 4] = [
            (
                TransportState::Connected,
                MobileBridgeTransportState::Connected,
            ),
            (
                TransportState::Connecting,
                MobileBridgeTransportState::Connecting,
            ),
            (
                TransportState::Reconnecting,
                MobileBridgeTransportState::Reconnecting,
            ),
            (TransportState::Closed, MobileBridgeTransportState::Closed),
        ];
        let sessions = self.all_sessions();
        let has = |state| {
            sessions
                .iter()
                .any(|session| session.relay_link_state() == state)
        };
        let best = BEST_FIRST.iter().find(|(state, _)| has(*state));
        best.map_or(MobileBridgeTransportState::Idle, |(_, shown)| *shown)
    }

    fn connection_signature(&self) -> String {
        let sessions = self.all_sessions();
        let mut of_devices: Vec<String> = sessions
            .iter()
            .map(|session| {
                format!(
                    "{}:{}",
                    session.device_id(),
                    session.connection_state().as_str()
                )
            })
            .collect();
        of_devices.sort();
        format!("{}|{}", self.relay_state().as_str(), of_devices.join(","))
    }

    fn plan_relay_state_notice(&self) {
        if self.relay_state_timer.get().is_some() {
            return;
        }
        let this = self.this.clone();
        let timer = self.parts.timers.after(RELAY_STATE_WINDOW, move || {
            let Some(bridge) = this.upgrade() else { return };
            bridge.relay_state_timer.take();
            let signature = bridge.connection_signature();
            let is_told = bridge.told_connections.borrow().as_ref() == Some(&signature);
            if !is_told {
                bridge.state_changed(Some(signature));
            }
        });
        self.relay_state_timer.set(Some(timer));
    }

    /// `emitStateChanged`
    pub(super) fn state_changed(&self, signature: Option<String>) {
        let signature = signature.unwrap_or_else(|| self.connection_signature());
        self.told_connections.replace(Some(signature));
        self.notices.tell(&BridgeNotice::StateChanged);
    }

    pub(super) fn dispose_session(&self, device_id: &str) {
        let session = self.sessions.borrow().get(device_id).cloned();
        if let Some(session) = session {
            session.dispose();
        }
        self.sessions.borrow_mut().shift_remove(device_id);
        self.end_subscriptions(device_id);
        self.connection_since.borrow_mut().remove(device_id);
    }

    pub(super) fn dispose_all_sessions(&self) {
        for session in self.all_sessions() {
            session.dispose();
        }
        let ended = self.sessions.take();
        drop(ended);
        let subscriptions: Vec<_> = self.subscriptions.borrow().values().cloned().collect();
        for of_device in subscriptions {
            of_device.dispose();
        }
        let ended = self.subscriptions.take();
        drop(ended);
    }
}
