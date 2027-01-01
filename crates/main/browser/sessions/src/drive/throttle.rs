//! Slowing a page down for an agent: its network, its processor time, and single requests.

use std::sync::Arc;

use kangentic_browser_cdp::{
    NO_NETWORK_CONDITIONS, NetworkConditions, RequestHoldRule, ThrottleState,
};
use kangentic_shared_domain::js;
use serde::{Deserialize, Serialize};

use crate::drive::pane_driver::BodyError;
use crate::registry::guest_stores::ThrottleOwners;
use crate::registry::guests::{Guest, Guests};

pub const MAX_CPU_SLOWDOWN: f64 = 20.0;
pub const MAX_REQUEST_HOLD_MS: f64 = 60_000.0;
pub const MAX_REQUEST_HOLD_RULES: usize = 10;
pub const MAX_NETWORK_LATENCY_MS: f64 = 60_000.0;
pub const MAX_NETWORK_KBPS: f64 = 1_000_000.0;

const IN_FORCE_NOTE: &str = "In force until you lift it, your session ends, the page moves to a new surface \
    (kangentic_browser_pop_out and kangentic_browser_dock start one with no throttle), or the user clicks or types in \
    the page. It reaches the page and its iframes, cross-site ones included, and while it is in force kangentic_browser_network and \
    kangentic_browser_console list the iframes' requests and messages too. A worker's own fetches are not held. Pass \
    reset: true when you are done, since the user sees this pane slowed too.";

/// The profiles of the browser's own DevTools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworkPreset {
    /// No throttle.
    #[serde(rename = "none")]
    None,
    #[serde(rename = "fast-4g")]
    Fast4g,
    #[serde(rename = "slow-4g")]
    Slow4g,
    #[serde(rename = "3g")]
    ThreeG,
    #[serde(rename = "offline")]
    Offline,
}

pub const NETWORK_PRESETS: [NetworkPreset; 5] = [
    NetworkPreset::None,
    NetworkPreset::Fast4g,
    NetworkPreset::Slow4g,
    NetworkPreset::ThreeG,
    NetworkPreset::Offline,
];

const fn online(latency_ms: f64, download_bytes: f64, upload_bytes: f64) -> NetworkConditions {
    NetworkConditions {
        offline: false,
        latency_ms,
        download_bytes_per_second: download_bytes,
        upload_bytes_per_second: upload_bytes,
    }
}

impl NetworkPreset {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Fast4g => "fast-4g",
            Self::Slow4g => "slow-4g",
            Self::ThreeG => "3g",
            Self::Offline => "offline",
        }
    }

    /// DevTools multiplies the latency and cuts the rates, because it holds a request and not its packets.
    const fn conditions(self) -> NetworkConditions {
        match self {
            Self::None => NO_NETWORK_CONDITIONS,
            Self::Fast4g => online(
                60.0 * 2.75,
                9_000_000.0 / 8.0 * 0.9,
                1_500_000.0 / 8.0 * 0.9,
            ),
            Self::Slow4g => online(150.0 * 3.75, 1_600_000.0 / 8.0 * 0.9, 750_000.0 / 8.0 * 0.9),
            Self::ThreeG => online(400.0 * 5.0, 500_000.0 / 8.0 * 0.8, 500_000.0 / 8.0 * 0.8),
            Self::Offline => NetworkConditions {
                offline: true,
                ..NO_NETWORK_CONDITIONS
            },
        }
    }
}

/// What an agent asks for. What is missing stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ThrottleRequest {
    pub network: Option<NetworkPreset>,
    pub latency_ms: Option<f64>,
    pub download_kbps: Option<f64>,
    pub upload_kbps: Option<f64>,
    /// How many times slower. 1 is none.
    pub cpu_slowdown: Option<f64>,
    pub delays: Option<Vec<RequestHoldRule>>,
}

impl ThrottleRequest {
    const fn names_the_network(&self) -> bool {
        self.network.is_some()
            || self.latency_ms.is_some()
            || self.download_kbps.is_some()
            || self.upload_kbps.is_some()
    }

    const fn names_anything(&self) -> bool {
        self.names_the_network() || self.cpu_slowdown.is_some() || self.delays.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkProfileReport {
    /// The preset's name, or `custom`.
    pub preset: &'static str,
    pub offline: bool,
    pub latency_ms: f64,
    /// `None` is no limit.
    pub download_kbps: Option<f64>,
    pub upload_kbps: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThrottleInForce {
    pub network: Option<NetworkProfileReport>,
    pub cpu_slowdown: f64,
    pub delays: Vec<RequestHoldRule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HeldRequests {
    pub now: usize,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThrottleOutcome {
    pub in_force: ThrottleInForce,
    pub held: HeldRequests,
    /// How many of the page's iframes it reaches.
    pub frames: usize,
    pub note: &'static str,
}

/// What a request does to the network.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NetworkChange {
    /// The request says nothing about it.
    Keep,
    Lift,
    Set(NetworkConditions),
}

/// Puts a request on top of what is in force. A preset starts over from its own numbers.
#[must_use]
pub fn resolve_network_conditions(
    request: &ThrottleRequest,
    current: Option<NetworkConditions>,
) -> NetworkChange {
    if !request.names_the_network() {
        return NetworkChange::Keep;
    }
    let base = request.network.map_or_else(
        || current.unwrap_or(NO_NETWORK_CONDITIONS),
        NetworkPreset::conditions,
    );
    let bytes_per_second = |kbps: f64| kbps * 1000.0 / 8.0;
    let resolved = NetworkConditions {
        offline: base.offline,
        latency_ms: request.latency_ms.unwrap_or(base.latency_ms),
        download_bytes_per_second: request
            .download_kbps
            .map_or(base.download_bytes_per_second, bytes_per_second),
        upload_bytes_per_second: request
            .upload_kbps
            .map_or(base.upload_bytes_per_second, bytes_per_second),
    };
    if resolved == NO_NETWORK_CONDITIONS {
        NetworkChange::Lift
    } else {
        NetworkChange::Set(resolved)
    }
}

fn describe_network(conditions: NetworkConditions) -> NetworkProfileReport {
    let kbps = |bytes_per_second: f64| {
        (bytes_per_second >= 0.0).then(|| js::round(bytes_per_second * 8.0 / 100.0) / 10.0)
    };
    let preset = NETWORK_PRESETS
        .into_iter()
        .find(|preset| *preset != NetworkPreset::None && preset.conditions() == conditions);
    NetworkProfileReport {
        preset: preset.map_or("custom", NetworkPreset::as_str),
        offline: conditions.offline,
        latency_ms: conditions.latency_ms,
        download_kbps: kbps(conditions.download_bytes_per_second),
        upload_kbps: kbps(conditions.upload_bytes_per_second),
    }
}

fn describe_state(state: &ThrottleState) -> Option<ThrottleInForce> {
    #[expect(clippy::float_cmp, reason = "a lifted slowdown is set to exactly 1")]
    let is_full_speed = state.cpu_throttling_rate == 1.0;
    if state.network.is_none() && is_full_speed && state.request_hold_rules.is_empty() {
        return None;
    }
    Some(ThrottleInForce {
        network: state.network.map(describe_network),
        cpu_slowdown: state.cpu_throttling_rate,
        delays: state.request_hold_rules.clone(),
    })
}

/// What slows this page, or `None`.
#[must_use]
pub fn describe_throttle(guest: &Guest) -> Option<ThrottleInForce> {
    describe_state(&guest.driver.throttle_state()?)
}

fn outcome_for(guest: &Guest) -> ThrottleOutcome {
    let state = guest.driver.throttle_state();
    let in_force = state.as_ref().and_then(describe_state);
    ThrottleOutcome {
        note: if in_force.is_some() {
            IN_FORCE_NOTE
        } else {
            "Nothing is throttled on this surface."
        },
        in_force: in_force.unwrap_or(ThrottleInForce {
            network: None,
            cpu_slowdown: 1.0,
            delays: Vec::new(),
        }),
        held: HeldRequests {
            now: state.as_ref().map_or(0, |state| state.held_now),
            total: state.as_ref().map_or(0, |state| state.held_total),
        },
        frames: state.map_or(0, |state| state.frame_count),
    }
}

fn accepted(was_accepted: bool, what: &str) -> Result<(), BodyError> {
    if was_accepted {
        return Ok(());
    }
    Err(BodyError::Other(format!(
        "Chromium refused the {what} for this surface. The debugger may have been detached (opening DevTools on the \
         pane does that). Call kangentic_browser_throttle with no arguments to see what is in force."
    )))
}

async fn change(guest: &Guest, request: ThrottleRequest) -> Result<(), BodyError> {
    let current = guest
        .driver
        .throttle_state()
        .and_then(|state| state.network);
    let network = match resolve_network_conditions(&request, current) {
        NetworkChange::Keep => None,
        NetworkChange::Lift => Some(None),
        NetworkChange::Set(conditions) => Some(Some(conditions)),
    };
    if let Some(network) = network {
        accepted(
            guest.driver.set_network_conditions(network).await,
            "network throttle",
        )?;
    }
    if let Some(rate) = request.cpu_slowdown {
        accepted(
            guest.driver.set_cpu_throttling_rate(rate).await,
            "CPU slowdown",
        )?;
    }
    if let Some(delays) = request.delays {
        accepted(
            guest.driver.set_request_holds(delays).await,
            "request holds",
        )?;
    }
    Ok(())
}

/// Lifts all three, each whether or not the others worked.
pub(crate) async fn lift(guest: &Guest) -> bool {
    let network = guest.driver.set_network_conditions(None).await;
    let cpu = guest.driver.set_cpu_throttling_rate(1.0).await;
    let holds = guest.driver.set_request_holds(Vec::new()).await;
    network && cpu && holds
}

pub struct Throttles {
    guests: Arc<Guests>,
    owners: Arc<ThrottleOwners>,
}

impl Throttles {
    #[must_use]
    pub const fn new(guests: Arc<Guests>, owners: Arc<ThrottleOwners>) -> Self {
        Self { guests, owners }
    }

    /// Changes what slows a page. A request that names nothing only says what is in force.
    ///
    /// # Errors
    /// When the browser refuses one of them. What it took before stays, and still ends with its session.
    pub async fn apply(
        &self,
        guest: &Guest,
        request: ThrottleRequest,
        owner_session_id: Option<&str>,
    ) -> Result<ThrottleOutcome, BodyError> {
        let names_anything = request.names_anything();
        let changed = change(guest, request).await;
        if names_anything {
            if describe_throttle(guest).is_some() {
                self.owners.remember(guest.id, owner_session_id);
            } else {
                self.owners.forget(guest.id);
            }
        }
        changed.map(|()| outcome_for(guest))
    }

    /// # Errors
    /// When the browser refuses to lift one of them.
    pub async fn clear(&self, guest: &Guest) -> Result<ThrottleOutcome, BodyError> {
        accepted(lift(guest).await, "reset")?;
        self.owners.forget(guest.id);
        Ok(outcome_for(guest))
    }

    /// Lifts what an agent session that ended had set. One page does not wait for another.
    pub async fn release_for_session(&self, session_id: &str) {
        let releases: Vec<_> = self
            .owners
            .guests_of_session(session_id)
            .into_iter()
            .filter_map(|id| {
                self.owners.forget(id);
                let guest = self.guests.live(id)?;
                Some(tokio::spawn(async move { lift(&guest).await }))
            })
            .collect();
        for release in releases {
            // A page that refuses is left as it is, and it goes with its pane.
            let _ = release.await;
        }
    }
}
