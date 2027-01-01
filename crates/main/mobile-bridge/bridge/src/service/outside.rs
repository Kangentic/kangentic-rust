//! What the phone link is made with.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::Timers;
use kangentic_analytics::analytics::client::Analytics;
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_analytics::analytics::usage::{AnalyticsFeature, UsageAnalytics};
use kangentic_analytics::outside::{Clock, Files};
use kangentic_automations::app::ErrorFacts;
use kangentic_boards_shared::shared::secrets::SecretVault;
use kangentic_mobile_bridge_relay::push::registration_store::{
    GuardedWrites, PushRegistrationStore,
};
use kangentic_mobile_bridge_relay::push::wake_channel::WakeChannel;
use kangentic_mobile_bridge_relay::report::BridgeReports;
use kangentic_mobile_bridge_relay::transport::factory::TransportFactory;
use kangentic_protocol::crypto::random::RandomSource;
use kangentic_pty_lifecycle::readers::file_watcher::FileWatches;
use kangentic_workflows::agent::agent_app::Background;
use tokio::runtime::Handle;

use crate::identity::IdentityStore;
use crate::report::PhoneReports;
use crate::roster_store::RosterStore;
use crate::session::bridge_session::SessionTransport;
use crate::session::forced_redial_reason::ForcedRedialReason;

/// Makes the connections to the relay.
pub trait Relay {
    /// One for a slot, which dials once it is told to. The label is for the log.
    fn transport(
        &self,
        relay_url: &str,
        slot_id: &str,
        log_label: &str,
    ) -> Arc<dyn SessionTransport>;
}

impl Relay for TransportFactory {
    fn transport(
        &self,
        relay_url: &str,
        slot_id: &str,
        log_label: &str,
    ) -> Arc<dyn SessionTransport> {
        Arc::new(self.create(relay_url, slot_id, Some(log_label)))
    }
}

/// What the usage statistics count of the link.
pub trait BridgeUsage {
    /// A phone's session was opened.
    fn bridge_used(&self);

    fn forced_redial(&self, reason: ForcedRedialReason);
}

pub struct DesktopUsage {
    pub usage: Arc<UsageAnalytics>,
    pub analytics: Arc<Analytics>,
}

impl BridgeUsage for DesktopUsage {
    fn bridge_used(&self) {
        self.usage
            .track_feature_used(AnalyticsFeature::MobileBridge);
    }

    fn forced_redial(&self, reason: ForcedRedialReason) {
        let props = [("reason".to_owned(), reason.as_str().into())];
        self.analytics.track_event(
            "mobile_bridge_forced_redial",
            Some(props.into_iter().collect()),
        );
    }
}

/// What a development build pairs a phone with that runs on the same computer. A build for users passes none.
pub struct DevPairingParts {
    /// [`dev_pairing_folder`](crate::dev_quick_pair::dev_pairing_folder)
    pub folder: PathBuf,
    pub files: Arc<dyn Files>,
    pub writes: Arc<dyn GuardedWrites>,
    pub watches: Rc<dyn FileWatches>,
}

pub struct MobileBridgeParts {
    pub identities: Rc<IdentityStore>,
    pub vault: Arc<SecretVault>,
    pub roster: Arc<RosterStore>,
    pub registrations: Arc<PushRegistrationStore>,
    pub relay: Rc<dyn Relay>,
    pub wake_channel: Arc<dyn WakeChannel>,
    pub usage: Rc<dyn BridgeUsage>,
    pub dev_pairing: Option<DevPairingParts>,
    /// Both of these are the one [`MobileBridgeReporter`](crate::report::MobileBridgeReporter).
    pub reports: Arc<dyn BridgeReports>,
    pub phone_reports: Rc<dyn PhoneReports>,
    /// Where a verb that failed is reported.
    pub verb_reports: Arc<dyn ErrorReports>,
    pub facts: Rc<dyn ErrorFacts>,
    pub random: Arc<dyn RandomSource>,
    /// The date, for the parts that run on threads of their own.
    pub clock: Arc<dyn Clock>,
    /// The clock of `timers`.
    pub app_clock: Rc<dyn kangentic_activity_tracking::Clock>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
    /// For the timers of a pairing and of the notifications.
    pub runtime: Handle,
}
