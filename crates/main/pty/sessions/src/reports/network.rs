//! `launch-network-state.ts`: whether this computer had a working network, as a word in a launch report.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_pty_lifecycle::main_thread::MainThread;
use tokio::sync::oneshot;

use crate::turns::{Answer, begin, settled};
use crate::words::words;

words! {
    pub enum NetworkState {
        Online = "online",
        Offline = "offline",
        NoDns = "no_dns",
        /// A failure that says nothing about names, or no check at all.
        Unknown = "unknown",
    }
}

/// The host the updater already looks up, so the check reaches nowhere new.
const NETWORK_CHECK_HOST: &str = "github.com";
/// A lookup that takes longer reads as [`NetworkState::NoDns`].
pub const NETWORK_LOOKUP_BOUND: Duration = Duration::from_secs(3);
/// How long one answer stands for every launch that asks.
pub const NETWORK_CHECK_REUSE_MS: f64 = 10_000.0;
/// The resolver's own words, as Node has them, for a name it could not look up.
const NAME_FAILURE_CODES: [&str; 7] = [
    "ENOTFOUND",
    "EAI_AGAIN",
    "EAI_FAIL",
    "EAI_NONAME",
    "ENODATA",
    "ESERVFAIL",
    "ETIMEOUT",
];

/// A lookup that failed, with Node's code for it. `None` when there is none, or the lookup never started.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the name could not be looked up")]
pub struct LookupError(pub Option<String>);

/// What the check asks of the computer.
pub trait Network {
    /// `net.isOnline() === false`. Electron says so only when it is sure.
    fn is_offline(&self) -> bool;

    /// `dns.lookup(host)`. It starts within the call.
    fn look_up(&self, host: &str) -> LocalBoxFuture<'static, Result<(), LookupError>>;
}

/// The check. The app has one, so a burst of launches makes one lookup.
pub struct NetworkCheck {
    main: MainThread,
    network: Rc<dyn Network>,
    in_flight: RefCell<Option<Answer<NetworkState>>>,
    last_answer: Cell<Option<(NetworkState, f64)>>,
    /// A lookup cannot be called off, and holds a thread. While one is out, no other starts.
    is_lookup_out: Cell<bool>,
}

impl NetworkCheck {
    #[must_use]
    pub fn new(main: MainThread, network: Rc<dyn Network>) -> Rc<Self> {
        Rc::new(Self {
            main,
            network,
            in_flight: RefCell::default(),
            last_answer: Cell::default(),
            is_lookup_out: Cell::default(),
        })
    }

    /// `networkStateNow()`
    pub fn state_now(self: &Rc<Self>) -> Answer<NetworkState> {
        if let Some(state) = self.state_if_known() {
            return settled(state);
        }
        if let Some(check) = &*self.in_flight.borrow() {
            return check.clone();
        }
        let this = self.clone();
        let check = begin(&self.main, async move {
            let state = if this.network.is_offline() {
                NetworkState::Offline
            } else {
                this.look_up().await
            };
            this.last_answer
                .set(Some((state, this.main.timers.now_ms())));
            drop(this.in_flight.take());
            state
        });
        // It has an answer already when it had nothing to wait for.
        if check.peek().is_none() {
            self.in_flight.replace(Some(check.clone()));
        }
        check
    }

    async fn look_up(self: &Rc<Self>) -> NetworkState {
        if self.is_lookup_out.get() {
            return NetworkState::NoDns;
        }
        let (answer, answered) = oneshot::channel();
        let answer = Rc::new(Cell::new(Some(answer)));
        let tell = move |state: NetworkState| {
            if let Some(answer) = answer.take() {
                // Nobody waits any more when this fails.
                let _ = answer.send(state);
            }
        };
        let too_late = tell.clone();
        let bound = self
            .main
            .timers
            .after(NETWORK_LOOKUP_BOUND, move || too_late(NetworkState::NoDns));
        self.is_lookup_out.set(true);
        let lookup = self.network.look_up(NETWORK_CHECK_HOST);
        let this = self.clone();
        self.main.spawn(async move {
            let found = lookup.await;
            this.is_lookup_out.set(false);
            this.main.timers.clear(bound);
            tell(state_of(&found));
        });
        answered.await.unwrap_or(NetworkState::Unknown)
    }

    /// `networkStateIfKnown()`: the last answer while it still stands.
    #[must_use]
    pub fn state_if_known(&self) -> Option<NetworkState> {
        let (state, at) = self.last_answer.get()?;
        (self.main.timers.now_ms() - at <= NETWORK_CHECK_REUSE_MS).then_some(state)
    }
}

fn state_of(found: &Result<(), LookupError>) -> NetworkState {
    match found {
        Ok(()) => NetworkState::Online,
        Err(LookupError(Some(code))) if NAME_FAILURE_CODES.contains(&code.as_str()) => {
            NetworkState::NoDns
        }
        Err(_) => NetworkState::Unknown,
    }
}
