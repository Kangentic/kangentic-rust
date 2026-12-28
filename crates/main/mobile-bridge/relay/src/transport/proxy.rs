//! Whether this computer reaches the relay through a proxy.

use std::collections::HashMap;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use http::{HeaderValue, Uri};
use hyper_util::client::proxy::matcher::Matcher;
use tokio::runtime::Handle;
use url::Url;

use kangentic_analytics::outside::{BoxError, Clock};

const PROXY_DECISION_TTL_MS: i64 = 60_000;

/// The proxy to use first.
#[derive(Clone)]
pub struct Proxy {
    /// `http://host:port`, or `socks5://host:port`.
    pub address: Uri,
    /// The `Proxy-Authorization` header, for an HTTP one that wants a password.
    pub authorization: Option<HeaderValue>,
}

/// `None` is a direct connection.
pub type ProxyLookup = Pin<Box<dyn Future<Output = Result<Option<Proxy>, BoxError>> + Send>>;

/// The computer's proxy settings, which `session.resolveProxy` reads in the original.
pub trait SystemProxy: Send + Sync {
    /// `origin` is `https://host` or `http://host`, with a port when it is not the usual one.
    fn resolve(&self, origin: &str) -> ProxyLookup;
}

/// Reads the settings of Windows and macOS, and the `*_PROXY` variables everywhere.
///
/// Three things Chromium does are not done. It runs a proxy script (PAC) and looks for one (WPAD), it takes a
/// `socks=` entry of the Windows settings, and `<local>` in their exceptions leaves out every name without a
/// dot.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReadSystemProxy;

/// Whether Chromium reaches this host with no proxy, whatever the settings say. That is this computer, and an
/// address that is good on the local link only.
#[must_use]
pub fn is_never_proxied(host: &str) -> bool {
    let address = host.trim_start_matches('[').trim_end_matches(']');
    match address.parse() {
        Ok(IpAddr::V4(address)) => address.is_loopback() || address.is_link_local(),
        Ok(IpAddr::V6(address)) => address.is_loopback() || address.is_unicast_link_local(),
        Err(_) => {
            let name = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
            name == "localhost" || name.ends_with(".localhost")
        }
    }
}

impl SystemProxy for ReadSystemProxy {
    fn resolve(&self, origin: &str) -> ProxyLookup {
        let origin = origin.parse::<Uri>();
        Box::pin(async move {
            let origin = origin?;
            if origin.host().is_some_and(is_never_proxied) {
                return Ok(None);
            }
            let found =
                tokio::task::spawn_blocking(move || Matcher::from_system().intercept(&origin));
            Ok(found.await?.map(|proxy| Proxy {
                address: proxy.uri().clone(),
                authorization: proxy.basic_auth().cloned(),
            }))
        })
    }
}

/// The address the settings are asked about: a relay's, as a page's. `None` when there is none.
#[must_use]
pub fn proxy_origin(relay_url: &str) -> Option<String> {
    let url = Url::parse(relay_url).ok()?;
    let host = url.host_str()?;
    let scheme = if url.scheme() == "ws" {
        "http"
    } else {
        "https"
    };
    let origin = Url::parse(&format!("{scheme}://{host}")).ok()?;
    let port = url
        .port()
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    Some(format!("{}{port}", origin.origin().ascii_serialization()))
}

#[derive(Default)]
struct Decision {
    is_proxied: bool,
    checked_at: i64,
    is_in_flight: bool,
}

type Decisions = Arc<Mutex<HashMap<String, Decision>>>;

fn locked(decisions: &Decisions) -> MutexGuard<'_, HashMap<String, Decision>> {
    decisions.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The last answer for each relay. Every client of the app shares it.
pub struct ProxyDecisions {
    system: Arc<dyn SystemProxy>,
    clock: Arc<dyn Clock>,
    runtime: Handle,
    decisions: Decisions,
}

impl ProxyDecisions {
    #[must_use]
    pub fn new(system: Arc<dyn SystemProxy>, clock: Arc<dyn Clock>, runtime: Handle) -> Self {
        Self {
            system,
            clock,
            runtime,
            decisions: Decisions::default(),
        }
    }

    /// Whether the last answer was a proxy. An answer older than a minute is asked for again, and counts
    /// until the new one is there. The first call therefore says `false`.
    #[must_use]
    pub fn is_proxied(&self, relay_url: &str) -> bool {
        let Some(origin) = proxy_origin(relay_url) else {
            return false;
        };
        let is_proxied = {
            let mut decisions = locked(&self.decisions);
            let decision = decisions.entry(origin.clone()).or_default();
            if decision.is_in_flight
                || self.clock.now() - decision.checked_at < PROXY_DECISION_TTL_MS
            {
                return decision.is_proxied;
            }
            decision.is_in_flight = true;
            decision.is_proxied
        };
        let lookup = self.system.resolve(&origin);
        let decisions = Arc::clone(&self.decisions);
        let clock = Arc::clone(&self.clock);
        self.runtime.spawn(async move {
            // Settings that cannot be read are no proxy.
            let found = lookup.await.ok().flatten();
            let decision = Decision {
                is_proxied: found.is_some(),
                checked_at: clock.now(),
                is_in_flight: false,
            };
            locked(&decisions).insert(origin, decision);
        });
        is_proxied
    }
}
