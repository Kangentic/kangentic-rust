//! The phone link as the app holds it: one for the whole run.
//!
//! It opens a session for each paired phone while the link is on, pairs new ones, changes and ends what a
//! phone may do, and passes what happens to the notifications.
//!
//! It lives on the app's thread. The desktop's own screens hear of changes through [`BridgeNotice`].

mod links;
mod outside;
mod pairing;
pub mod push;
mod storage;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use futures_util::future::{LocalBoxFuture, Shared};
use indexmap::IndexMap;
use jiff::Timestamp;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::app::Failure;
use kangentic_ipc_handlers::app::WatchedSessions;
use kangentic_mobile_bridge_relay::pairing::service::sanitize_device_name;
use kangentic_mobile_bridge_relay::push::registration_store::Registrations as _;
use kangentic_protocol::capabilities::levels::{
    capabilities_for_level, level_for_capabilities, same_verb_set,
};
use kangentic_protocol::capabilities::verbs::{CapabilitySet, CapabilityVerb};
use kangentic_protocol::crypto::primitives::bytes_to_hex;
use kangentic_protocol::events::event::{BoardChange, BoardEventPayload, BridgeEvent};
use kangentic_pty_sessions::manager::MobileTerminals;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::js::to_iso_string;
use kangentic_shared_types::{
    MobileBridgeStatus, MobileDeviceConnectionState, MobilePairedDevice,
    MobilePairingConfirmedPayload, MobilePairingEndedPayload, MobilePairingSasPayload, Number,
    OrUnknown,
};
use kangentic_transition_engine::spawn_progress::SpawnProgress;

pub use self::outside::{BridgeUsage, DesktopUsage, DevPairingParts, MobileBridgeParts, Relay};
pub use self::pairing::PairingStart;

use self::pairing::ActivePairing;
use self::push::Notifications;
use crate::app::{Asked, PhoneApp};
use crate::capability_router::CapabilityRouter;
use crate::dev_quick_pair::{DevPairingHost, DevQuickPair, DevQuickPairParts};
use crate::handlers::read_board::BOARD_KEY_PREFIX;
use crate::handlers::read_diff::DIFF_KEY_PREFIX;
use crate::handlers::read_stream::{
    STREAM_KEY_PREFIX, TERMINAL_STREAM_KEY_PREFIX, terminal_stream_key,
};
use crate::handlers::register::{HandlerParts, register_capability_handlers};
use crate::handlers::send_event::send_event;
use crate::handlers::terminal_size_guard::{SIZE_GUARD_KEY_PREFIX, size_guard_key};
use crate::identity::BridgeIdentity;
use crate::listeners::{Listeners, Listening};
use crate::queue_place_feed::QueuePlaceFeed;
use crate::request_spans::BlockProbe;
use crate::roster_store::RosterError;
use crate::session::bridge_session::BridgeSession;
use crate::session::forced_redial_reason::ForcedRedialReason;
use crate::session::subscription_registry::SubscriptionRegistry;
use crate::session_lifecycle_feed::SessionLifecycleFeed;
use crate::spawn_progress_feed::SpawnProgressFeed;

/// How the keys of the subscriptions begin that end with a verb.
const fn subscription_prefix(verb: CapabilityVerb) -> Option<&'static str> {
    match verb {
        CapabilityVerb::ReadStream => Some(STREAM_KEY_PREFIX),
        CapabilityVerb::ReadBoard => Some(BOARD_KEY_PREFIX),
        CapabilityVerb::ReadDiff => Some(DIFF_KEY_PREFIX),
        CapabilityVerb::InteractiveTerminal => Some(SIZE_GUARD_KEY_PREFIX),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MobileBridgeConfig {
    pub enabled: bool,
    pub relay_url: String,
}

/// What the desktop's own screens are told.
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeNotice {
    /// `stateChanged`: the status or the list of phones may read otherwise now.
    StateChanged,
    /// `terminalStreamsChanged`: the sessions whose terminal a phone shows.
    TerminalStreamsChanged(Vec<String>),
    PairingSas(MobilePairingSasPayload),
    PairingConfirmed(MobilePairingConfirmedPayload),
    PairingEnded(MobilePairingEndedPayload),
}

/// The rest of the app, which is there later than the link.
pub struct BridgeContext {
    pub app: PhoneApp,
    /// The same sessions, for the notices that wait for a Design agent.
    pub watched_sessions: Rc<dyn WatchedSessions>,
    pub spawn_progress: Rc<SpawnProgress>,
}

/// What works once the app is there. Dropping it ends nothing by itself.
struct Attached {
    app: PhoneApp,
    lifecycle_feed: Rc<SessionLifecycleFeed>,
    queue_feed: Rc<QueuePlaceFeed>,
    progress_feed: Rc<SpawnProgressFeed>,
    notifications: Notifications,
}

type SharedWork<T> = Shared<LocalBoxFuture<'static, T>>;

/// `MobileBridgeService`
pub struct MobileBridge {
    this: Weak<Self>,
    parts: MobileBridgeParts,
    router: Rc<CapabilityRouter>,
    block_probe: Rc<BlockProbe>,
    config: RefCell<MobileBridgeConfig>,
    identity: RefCell<Option<BridgeIdentity>>,
    is_storage_secure: Cell<bool>,
    storage_warmup: RefCell<Option<SharedWork<()>>>,
    is_launch_grant_applied: Cell<bool>,
    identity_creation: RefCell<Option<SharedWork<Result<BridgeIdentity, Caught>>>>,
    active_pairing: RefCell<Option<Rc<ActivePairing>>>,
    sessions: RefCell<IndexMap<String, Rc<BridgeSession>>>,
    subscriptions: RefCell<IndexMap<String, Rc<SubscriptionRegistry>>>,
    /// Since when each phone's connection is what it is.
    connection_since: RefCell<HashMap<String, String>>,
    is_syncing: Cell<bool>,
    sync_again: Cell<bool>,
    dev_quick_pair: Option<Rc<DevQuickPair>>,
    attached: RefCell<Option<Rc<Attached>>>,
    notices: Listeners<BridgeNotice>,
    told_connections: RefCell<Option<String>>,
    relay_state_timer: Cell<Option<TimerId>>,
    is_streams_notice_planned: Cell<bool>,
    told_streams: RefCell<Vec<String>>,
    /// The forced redials that were counted. Each kind counts once in a run.
    counted_redials: RefCell<Vec<ForcedRedialReason>>,
    is_disposed: Cell<bool>,
}

/// Why a phone's rights were not changed, or not told of.
#[derive(Debug, thiserror::Error)]
pub enum GrantError {
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The projects could not be read. The rights are changed by then.
    #[error("{0}")]
    Projects(Failure),
}

fn no_such_device(device_id: &str) -> RosterError {
    RefusalError::new(format!("No such paired device: {device_id}")).into()
}

/// What a development build's pairing asks of the link.
struct DevHost(Weak<MobileBridge>);

impl DevPairingHost for DevHost {
    fn identity(&self) -> Option<BridgeIdentity> {
        self.0.upgrade()?.identity()
    }

    fn relay_url(&self) -> String {
        let bridge = self.0.upgrade();
        bridge.map_or_else(String::new, |bridge| {
            bridge.config.borrow().relay_url.clone()
        })
    }

    fn on_roster_changed(&self) {
        if let Some(bridge) = self.0.upgrade() {
            bridge.sync_sessions();
            bridge.state_changed(None);
        }
    }
}

/// What the terminals ask about the phones.
struct TerminalsOfPhones(Weak<MobileBridge>);

impl TerminalsOfPhones {
    fn any_phone_has(&self, key: &str) -> bool {
        self.0
            .upgrade()
            .is_some_and(|bridge| bridge.any_phone_has(key))
    }
}

impl MobileTerminals for TerminalsOfPhones {
    fn is_size_held(&self, session_id: &str) -> bool {
        self.any_phone_has(&size_guard_key(session_id))
    }

    fn has_stream_subscriber(&self, session_id: &str) -> bool {
        self.any_phone_has(&terminal_stream_key(session_id))
    }
}

impl MobileBridge {
    #[must_use]
    pub fn new(config: MobileBridgeConfig, mut parts: MobileBridgeParts) -> Rc<Self> {
        let dev_pairing = parts.dev_pairing.take();
        Rc::new_cyclic(|this: &Weak<Self>| Self {
            this: this.clone(),
            router: Rc::new(CapabilityRouter::new(
                Arc::clone(&parts.verb_reports),
                Rc::clone(&parts.facts),
            )),
            block_probe: BlockProbe::new(Rc::clone(&parts.app_clock), Rc::clone(&parts.timers)),
            config: RefCell::new(config),
            identity: RefCell::default(),
            is_storage_secure: Cell::new(false),
            storage_warmup: RefCell::default(),
            is_launch_grant_applied: Cell::new(false),
            identity_creation: RefCell::default(),
            active_pairing: RefCell::default(),
            sessions: RefCell::default(),
            subscriptions: RefCell::default(),
            connection_since: RefCell::default(),
            is_syncing: Cell::new(false),
            sync_again: Cell::new(false),
            dev_quick_pair: dev_pairing.map(|dev| {
                DevQuickPair::new(DevQuickPairParts {
                    folder: dev.folder,
                    host: Rc::new(DevHost(this.clone())),
                    roster: Arc::clone(&parts.roster),
                    files: dev.files,
                    writes: dev.writes,
                    watches: dev.watches,
                })
            }),
            attached: RefCell::default(),
            notices: Listeners::default(),
            told_connections: RefCell::default(),
            relay_state_timer: Cell::default(),
            is_streams_notice_planned: Cell::new(false),
            told_streams: RefCell::default(),
            counted_redials: RefCell::default(),
            is_disposed: Cell::new(false),
            parts,
        })
    }

    /// Hears every notice until the answer is dropped.
    pub fn on_notice(&self, listener: impl Fn(&BridgeNotice) + 'static) -> Listening<BridgeNotice> {
        self.notices.add(listener)
    }

    fn attached(&self) -> Option<Rc<Attached>> {
        self.attached.borrow().clone()
    }

    fn identity(&self) -> Option<BridgeIdentity> {
        self.identity.borrow().clone()
    }

    /// Now, as the app writes it down.
    fn stamp(&self) -> String {
        #[expect(clippy::cast_possible_truncation, reason = "a date in milliseconds")]
        let now =
            Timestamp::from_millisecond(self.parts.timers.now_ms() as i64).unwrap_or_default();
        to_iso_string(now)
    }

    /// Connects the link to the rest of the app. Call it once.
    pub fn attach_context(self: &Rc<Self>, context: BridgeContext) {
        let BridgeContext {
            app,
            watched_sessions,
            spawn_progress,
        } = context;
        let timers: Rc<Timers> = Rc::clone(&app.timers);
        app.sessions
            .set_mobile_terminals(Rc::new(TerminalsOfPhones(self.this.clone())));

        let boards = Rc::clone(&app.boards);
        let progress_feed = SpawnProgressFeed::new(
            Box::new(move |task_id| {
                Ok(push::find_task(&*boards, task_id)?.map(|found| found.project_id))
            }),
            Rc::clone(&timers),
            Rc::clone(&self.parts.phone_reports),
        );
        progress_feed.start(&spawn_progress);

        let boards = Rc::clone(&app.boards);
        let queue_feed = QueuePlaceFeed::new(
            Box::new(move || boards.queue()),
            Rc::clone(&timers),
            Rc::clone(&self.parts.phone_reports),
        );
        queue_feed.start(app.sessions.events());

        let this = self.this.clone();
        register_capability_handlers(
            &self.router,
            HandlerParts {
                app: app.clone(),
                registrations: Arc::clone(&self.parts.registrations),
                spawn_progress: Rc::clone(&progress_feed),
                queue_places: Rc::clone(&queue_feed),
                subscriptions_of: Rc::new(move |device_id| {
                    let bridge = this.upgrade();
                    // Nobody asks a link that is gone.
                    bridge.map_or_else(Rc::default, |bridge| bridge.subscriptions_of(device_id))
                }),
            },
        );

        let lifecycle_feed = SessionLifecycleFeed::new(
            Rc::clone(&app.sessions),
            Rc::clone(&app.board_events),
            Rc::clone(&timers),
        );
        lifecycle_feed.start(app.sessions.events());

        let notifications = self.start_notifications(&app, watched_sessions, &spawn_progress);
        self.attached.replace(Some(Rc::new(Attached {
            app,
            lifecycle_feed,
            queue_feed,
            progress_feed,
            notifications,
        })));
        drop(self.when_storage_ready());
    }

    /// Gives each phone with a fixed level the verbs that came with an update.
    fn grant_new_verbs_by_level(&self) {
        let Some(identity) = self.identity() else {
            return;
        };
        for device in self.parts.roster.load(&identity).devices {
            let Some(target) = capabilities_for_level(device.access.access_level) else {
                continue;
            };
            if same_verb_set(&device.device().capabilities, target) {
                continue;
            }
            if let Err(error) = self.set_device_capabilities(device.device_id(), target) {
                tracing::warn!(%error, "[mobile-bridge] could not grant the verbs of a level");
            }
        }
    }

    fn subscriptions_of(&self, device_id: &str) -> Rc<SubscriptionRegistry> {
        let mut subscriptions = self.subscriptions.borrow_mut();
        let of_device = subscriptions
            .entry(device_id.to_owned())
            .or_insert_with(|| {
                let this = self.this.clone();
                Rc::new(SubscriptionRegistry::new(Some(Box::new(move || {
                    if let Some(bridge) = this.upgrade() {
                        bridge.plan_streams_notice();
                    }
                }))))
            });
        Rc::clone(of_device)
    }

    fn known_subscriptions(&self, device_id: &str) -> Option<Rc<SubscriptionRegistry>> {
        self.subscriptions.borrow().get(device_id).cloned()
    }

    fn end_subscriptions(&self, device_id: &str) {
        if let Some(subscriptions) = self.known_subscriptions(device_id) {
            subscriptions.dispose();
        }
        self.subscriptions.borrow_mut().shift_remove(device_id);
    }

    fn any_phone_has(&self, key: &str) -> bool {
        let subscriptions = self.subscriptions.borrow();
        subscriptions.values().any(|of_device| of_device.has(key))
    }

    /// The sessions whose terminal a phone shows, sorted.
    #[must_use]
    pub fn terminal_streamed_session_ids(&self) -> Vec<String> {
        let mut session_ids: Vec<String> = Vec::new();
        for of_device in self.subscriptions.borrow().values() {
            let keys = of_device.keys();
            let streamed = keys
                .iter()
                .filter_map(|key| key.strip_prefix(TERMINAL_STREAM_KEY_PREFIX));
            session_ids.extend(streamed.map(str::to_owned));
        }
        session_ids.sort();
        session_ids.dedup();
        session_ids
    }

    /// Several changes of one moment are one notice, and none when the list is the same after them.
    fn plan_streams_notice(&self) {
        if self.is_disposed.get() || self.is_streams_notice_planned.replace(true) {
            return;
        }
        self.soon(|bridge| {
            bridge.is_streams_notice_planned.set(false);
            if bridge.is_disposed.get() {
                return;
            }
            let session_ids = bridge.terminal_streamed_session_ids();
            if *bridge.told_streams.borrow() == session_ids {
                return;
            }
            bridge.told_streams.replace(session_ids.clone());
            bridge
                .notices
                .tell(&BridgeNotice::TerminalStreamsChanged(session_ids));
        });
    }

    /// `queueMicrotask`: runs after what goes on now.
    fn soon(&self, work: impl FnOnce(&Self) + 'static) {
        let this = self.this.clone();
        self.parts.background.spawn(Box::pin(async move {
            if let Some(bridge) = this.upgrade() {
                work(&bridge);
            }
        }));
    }

    /// Takes the settings as they are now.
    pub fn reconcile(&self, config: MobileBridgeConfig) {
        let before = self.config.replace(config.clone());
        self.reconcile_dev_quick_pair();
        if !config.enabled && before.enabled {
            self.cancel_pairing(Some("Mobile bridge disabled"));
            self.dispose_all_sessions();
            return;
        }
        if config.enabled && config.relay_url != before.relay_url {
            self.dispose_all_sessions();
        }
        self.sync_sessions();
    }

    fn reconcile_dev_quick_pair(&self) {
        let Some(dev_quick_pair) = self.dev_quick_pair.clone() else {
            return;
        };
        if !self.config.borrow().enabled {
            dev_quick_pair.reconcile(false);
            return;
        }
        let this = self.this.clone();
        self.parts.background.spawn(Box::pin(async move {
            let Some(bridge) = this.upgrade() else { return };
            bridge.when_storage_ready().await;
            if bridge.is_disposed.get() {
                return;
            }
            if !bridge.config.borrow().enabled || !bridge.is_storage_secure.get() {
                dev_quick_pair.reconcile(false);
                return;
            }
            if let Err(error) = bridge.ensure_identity().await {
                let message = error.error().message.clone();
                tracing::warn!("[mobile-bridge] dev quick pair could not start: {message}");
                return;
            }
            if !bridge.is_disposed.get() {
                dev_quick_pair.reconcile(true);
            }
        }));
    }

    #[must_use]
    pub fn status(&self) -> MobileBridgeStatus {
        let config = self.config.borrow().clone();
        let is_storage_secure = self.is_storage_secure.get();
        let identity = self.identity().filter(|_| is_storage_secure);
        let paired = identity
            .as_ref()
            .map_or(0, |identity| self.parts.roster.load(identity).devices.len());
        #[expect(clippy::cast_precision_loss, reason = "a handful of phones")]
        let paired_device_count = Number::from(paired as f64);
        MobileBridgeStatus {
            enabled: config.enabled,
            secure_storage_available: is_storage_secure,
            identity_fingerprint: identity
                .map(|identity| bytes_to_hex(&identity.static_key_pair.public_key)),
            relay_url: config.relay_url,
            paired_device_count,
            pairing_in_progress: self.active_pairing.borrow().is_some(),
            relay_state: self.relay_state(),
        }
    }

    #[must_use]
    pub fn devices(&self) -> Vec<MobilePairedDevice> {
        let Some(identity) = self.identity() else {
            return Vec::new();
        };
        let devices = self.parts.roster.load(&identity).devices;
        let shown = devices.iter().map(|paired| {
            let (device, access) = (paired.device(), paired.access);
            let session = self.sessions.borrow().get(&device.device_id).cloned();
            let connection_state = session.map_or(MobileDeviceConnectionState::Idle, |session| {
                session.connection_state()
            });
            MobilePairedDevice {
                device_id: device.device_id.clone(),
                display_name: device.display_name.clone(),
                capabilities: device
                    .capabilities
                    .iter()
                    .map(|verb| OrUnknown::from_text(verb))
                    .collect(),
                access_level: OrUnknown::from_text(access.access_level.as_str()),
                added_by_dev_rig: access.added_by_dev_rig,
                paired_at: device.paired_at.clone(),
                connection_state: connection_state.into(),
                connection_state_since: self
                    .connection_since
                    .borrow()
                    .get(&device.device_id)
                    .cloned(),
            }
        });
        shown.collect()
    }

    /// # Errors
    /// When no such phone is paired.
    pub fn rename_device(&self, device_id: &str, display_name: &str) -> Result<(), RosterError> {
        let identity = self.identity().ok_or_else(|| no_such_device(device_id))?;
        let name = sanitize_device_name(display_name);
        self.parts
            .roster
            .set_display_name(&identity, device_id, &name)?;
        self.state_changed(None);
        Ok(())
    }

    /// Unpairs a phone, and tells it when it is there.
    ///
    /// # Errors
    /// When the list cannot be changed.
    pub fn revoke_device(&self, device_id: &str) -> Result<(), RosterError> {
        let session = self.sessions.borrow().get(device_id).cloned();
        if let Some(session) = session {
            session.send_goodbye();
        }
        self.drop_device(device_id)
    }

    fn drop_device(&self, device_id: &str) -> Result<(), RosterError> {
        self.parts.registrations.remove(device_id);
        let Some(identity) = self.identity() else {
            return Ok(());
        };
        self.parts.roster.revoke(&identity, device_id)?;
        self.dispose_session(device_id);
        self.state_changed(None);
        Ok(())
    }

    /// Changes what a phone may do, now and for its open session. A subscription that needs a verb it lost ends.
    ///
    /// # Errors
    /// When no such phone is paired. Also when the projects cannot be read, and then the rights are changed all the
    /// same and the screens do not hear of it, as in the original.
    pub fn set_device_capabilities(
        &self,
        device_id: &str,
        capabilities: &[CapabilityVerb],
    ) -> Result<(), GrantError> {
        let identity = self.identity().ok_or_else(|| no_such_device(device_id))?;
        let next: CapabilitySet = capabilities.iter().copied().collect();
        let grant = next.to_vec();
        let session = self.sessions.borrow().get(device_id).cloned();
        let previous = match &session {
            Some(session) => session.capabilities(),
            None => {
                let roster = self.parts.roster.load(&identity);
                let saved = roster.find(device_id);
                CapabilitySet::from_names(
                    saved.iter().flat_map(|saved| &saved.device().capabilities),
                )
            }
        };
        let level = level_for_capabilities(&grant);
        self.parts
            .roster
            .set_capabilities(&identity, device_id, &grant, level)?;
        if let Some(session) = &session {
            session.set_capabilities(next.clone());
        }
        let lost: Vec<CapabilityVerb> = previous
            .iter()
            .filter(|verb| !next.contains(*verb))
            .collect();
        let watched = self.watched_boards(device_id);
        self.close_subscriptions_of(device_id, &lost);
        if lost.contains(&CapabilityVerb::RegisterPush) {
            self.parts.registrations.remove(device_id);
        }
        if let Some(session) = session
            && !same_verb_set(&previous.to_vec(), &grant)
        {
            self.announce_grant(&session, watched)
                .map_err(GrantError::Projects)?;
        }
        self.state_changed(None);
        Ok(())
    }

    fn close_subscriptions_of(&self, device_id: &str, lost: &[CapabilityVerb]) {
        let Some(subscriptions) = self.known_subscriptions(device_id) else {
            return;
        };
        let prefixes: Vec<&str> = lost
            .iter()
            .filter_map(|verb| subscription_prefix(*verb))
            .collect();
        for key in subscriptions.keys() {
            if prefixes.iter().any(|prefix| key.starts_with(prefix)) {
                subscriptions.remove(&key);
            }
        }
    }

    fn watched_boards(&self, device_id: &str) -> Vec<String> {
        let subscriptions = self.known_subscriptions(device_id);
        let keys = subscriptions.map_or_else(Vec::new, |subscriptions| subscriptions.keys());
        keys.iter()
            .filter_map(|key| key.strip_prefix(BOARD_KEY_PREFIX))
            .map(str::to_owned)
            .collect()
    }

    /// A phone that watches no board is told for every project, because it reads its rights with any board.
    fn announce_grant(&self, session: &BridgeSession, watched: Vec<String>) -> Asked<()> {
        let project_ids = if watched.is_empty() {
            self.all_project_ids()?
        } else {
            watched
        };
        for project_id in project_ids {
            let event = BridgeEvent::Board {
                project_id,
                task_id: None,
                payload: BoardEventPayload {
                    change: BoardChange::GrantChanged,
                    ids: Vec::new(),
                },
            };
            send_event(session, &*self.parts.phone_reports, event);
        }
        Ok(())
    }

    fn all_project_ids(&self) -> Asked<Vec<String>> {
        let Some(attached) = self.attached() else {
            return Ok(Vec::new());
        };
        let projects = attached.app.boards.projects().list()?;
        Ok(projects.into_iter().map(|project| project.id).collect())
    }

    /// Lets go of every folder at or below this one, so that it can be removed.
    pub fn release_diff_handles_under(&self, path_prefix: &str) {
        if let Some(attached) = self.attached() {
            attached.app.diffs.release_under(path_prefix);
        }
    }

    /// Ends everything, at once. A second call does nothing.
    pub fn dispose(&self) {
        if self.is_disposed.replace(true) {
            return;
        }
        if let Some(timer) = self.relay_state_timer.take() {
            self.parts.timers.clear(timer);
        }
        if let Some(dev_quick_pair) = &self.dev_quick_pair {
            dev_quick_pair.stop();
        }
        let attached = self.attached();
        if let Some(attached) = &attached {
            attached.lifecycle_feed.dispose();
            attached.queue_feed.dispose();
            attached.progress_feed.dispose();
            attached.notifications.dispose();
        }
        self.cancel_pairing(Some("Mobile bridge service shutting down"));
        self.dispose_all_sessions();
        if let Some(attached) = attached {
            attached.app.diffs.close_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::TERMINAL_STREAM_KEY_PREFIX;
    use crate::tests::idle_bridge;

    #[test]
    fn a_notice_that_was_planned_is_not_told_once_the_link_is_closed() {
        let (bridge, background, log, _listening) = idle_bridge();
        let follows = |session_id: &str| {
            let key = format!("{TERMINAL_STREAM_KEY_PREFIX}{session_id}");
            bridge.subscriptions_of("phone-1").set(&key, || {});
        };
        follows("s1");
        background.run();
        let told = json!({ "at": 0, "tells": "terminalStreamsChanged", "value": ["s1"] });
        assert_eq!(log.entries(), std::slice::from_ref(&told));
        follows("s2");
        bridge.dispose();
        background.run();
        let entries = log.entries();
        let streams = entries
            .iter()
            .filter(|entry| entry["tells"] == "terminalStreamsChanged");
        assert_eq!(streams.collect::<Vec<_>>(), [&told]);
    }
}
