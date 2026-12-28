//! `src/main/remote/host-status.ts`: what the app shows of each host's connection.
//!
//! A drop is "reconnecting" at first and "unreachable" once it has lasted. A host another installation holds
//! is unreachable at once, and stays so through the hello that comes just before each refusal.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use jiff::Timestamp;
use kangentic_shared_domain::js::to_iso_string;
use kangentic_shared_domain::remote::{HOST_CONNECTION_NOT_UP, host_held_by_another_installation};
use kangentic_shared_types::SshHostConnectionState;
use serde::Serialize;

use crate::timers::Timers;
use crate::{Clock, lock};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HostConnectionStatus {
    pub state: SshHostConnectionState,
    pub detail: Option<String>,
    /// When the state last changed. New words alone do not count.
    pub since: String,
}

pub const DEFAULT_UNREACHABLE_AFTER: Duration = Duration::from_secs(20);

/// How long a hello has to stand before it counts: a host that is held refuses right after it.
pub const REFUSAL_AFTER_HELLO: Duration = Duration::from_millis(1500);

const PEER_HUNG_UP_PREFIX: &str = "the peer hung up: ";

fn text_of_link_detail(detail: Option<&str>) -> Option<&str> {
    detail.map(|detail| detail.strip_prefix(PEER_HUNG_UP_PREFIX).unwrap_or(detail))
}

fn is_held_by_another_installation(detail: Option<&str>) -> bool {
    host_held_by_another_installation(text_of_link_detail(detail))
}

/// Told the id of a host whose status changed.
pub type StatusListener = Arc<dyn Fn(&str) + Send + Sync>;

/// By the host's id.
type Statuses = HashMap<String, HostConnectionStatus>;

struct Book {
    /// The timers are set and canceled while this is held.
    statuses: Mutex<Statuses>,
    /// One for each host whose outage is not old enough yet.
    outages: Timers,
    /// One for each held host that said hello.
    connected_holds: Timers,
    unreachable_after: Duration,
    clock: Clock,
    on_change: StatusListener,
}

#[derive(Clone)]
pub struct HostStatusBook(Arc<Book>);

impl HostStatusBook {
    #[must_use]
    pub fn new(clock: Clock, unreachable_after: Duration, on_change: StatusListener) -> Self {
        Self(Arc::new(Book {
            statuses: Mutex::default(),
            outages: Timers::default(),
            connected_holds: Timers::default(),
            unreachable_after,
            clock,
            on_change,
        }))
    }

    #[must_use]
    pub fn get(&self, host_id: &str) -> Option<HostConnectionStatus> {
        lock(&self.0.statuses).get(host_id).cloned()
    }

    pub fn set(&self, host_id: &str, state: SshHostConnectionState, detail: Option<&str>) {
        self.change(host_id, |statuses| {
            self.apply(statuses, host_id, state, detail)
        });
    }

    /// Looks and writes under one lock, the timers included, and then tells of a change.
    fn change(&self, host_id: &str, decide: impl FnOnce(&mut Statuses) -> bool) {
        let has_changed = decide(&mut lock(&self.0.statuses));
        if has_changed {
            (self.0.on_change)(host_id);
        }
    }

    /// Whether the status is another one now.
    fn apply(
        &self,
        statuses: &mut Statuses,
        host_id: &str,
        state: SshHostConnectionState,
        detail: Option<&str>,
    ) -> bool {
        self.0.connected_holds.cancel(host_id);
        let previous = statuses.get(host_id);
        let same_state = previous.filter(|previous| previous.state == state);
        if same_state.is_some_and(|previous| previous.detail.as_deref() == detail) {
            return false;
        }
        let since = same_state.map_or_else(|| self.now(), |previous| previous.since.clone());
        let status = HostConnectionStatus {
            state,
            detail: detail.map(str::to_owned),
            since,
        };
        statuses.insert(host_id.to_owned(), status);
        self.update_outage_timer(host_id, state);
        true
    }

    /// What the link says of itself. Set [`HostStatusBook::set`] aside for what the user asked for.
    pub fn note_link(&self, host_id: &str, state: SshHostConnectionState, detail: Option<&str>) {
        self.change(host_id, |statuses| {
            self.apply_link(statuses, host_id, state, detail)
        });
    }

    fn apply_link(
        &self,
        statuses: &mut Statuses,
        host_id: &str,
        state: SshHostConnectionState,
        detail: Option<&str>,
    ) -> bool {
        if is_held_by_another_installation(detail) {
            let unreachable = SshHostConnectionState::Unreachable;
            return self.apply(statuses, host_id, unreachable, text_of_link_detail(detail));
        }
        let unreachable = statuses
            .get_mut(host_id)
            .filter(|previous| previous.state == SshHostConnectionState::Unreachable);
        let Some(previous) = unreachable else {
            return self.apply(statuses, host_id, state, detail);
        };
        match state {
            SshHostConnectionState::Connected
                if is_held_by_another_installation(previous.detail.as_deref()) =>
            {
                self.arm_connected_hold(host_id);
                false
            }
            // The link dials on. The host stays unreachable, with each new reason, until it connects.
            SshHostConnectionState::Connecting | SshHostConnectionState::Reconnecting => {
                self.0.connected_holds.cancel(host_id);
                let has_changed = detail.is_some() && detail != previous.detail.as_deref();
                if has_changed {
                    previous.detail = detail.map(str::to_owned);
                }
                has_changed
            }
            _ => self.apply(statuses, host_id, state, detail),
        }
    }

    pub fn remove(&self, host_id: &str) {
        let mut statuses = lock(&self.0.statuses);
        self.0.outages.cancel(host_id);
        self.0.connected_holds.cancel(host_id);
        statuses.remove(host_id);
    }

    pub fn dispose(&self) {
        let mut statuses = lock(&self.0.statuses);
        self.0.outages.cancel_all();
        self.0.connected_holds.cancel_all();
        statuses.clear();
    }

    fn now(&self) -> String {
        let now = i64::try_from((self.0.clock)()).ok();
        let now = now.and_then(|now| Timestamp::from_millisecond(now).ok());
        to_iso_string(now.unwrap_or_default())
    }

    fn arm_connected_hold(&self, host_id: &str) {
        if self.0.connected_holds.is_armed(host_id) {
            return;
        }
        let work = self.later(host_id, |book, statuses, host_id| {
            let is_still_held = statuses.get(host_id).is_some_and(|current| {
                current.state == SshHostConnectionState::Unreachable
                    && is_held_by_another_installation(current.detail.as_deref())
            });
            is_still_held && book.apply(statuses, host_id, SshHostConnectionState::Connected, None)
        });
        self.0
            .connected_holds
            .arm(host_id, REFUSAL_AFTER_HELLO, work);
    }

    fn update_outage_timer(&self, host_id: &str, state: SshHostConnectionState) {
        if !is_waiting(state) {
            self.0.outages.cancel(host_id);
            return;
        }
        if self.0.outages.is_armed(host_id) {
            return;
        }
        let work = self.later(host_id, |book, statuses, host_id| {
            let current = statuses.get(host_id);
            let Some(current) = current.filter(|current| is_waiting(current.state)).cloned() else {
                return false;
            };
            let detail = current.detail.as_deref().unwrap_or(HOST_CONNECTION_NOT_UP);
            book.apply(
                statuses,
                host_id,
                SshHostConnectionState::Unreachable,
                Some(detail),
            )
        });
        self.0.outages.arm(host_id, self.0.unreachable_after, work);
    }

    /// Work for a timer, which does not keep the book alive.
    fn later(
        &self,
        host_id: &str,
        work: fn(&Self, &mut Statuses, &str) -> bool,
    ) -> impl FnOnce() + Send + 'static {
        let book: Weak<Book> = Arc::downgrade(&self.0);
        let host_id = host_id.to_owned();
        move || {
            if let Some(book) = book.upgrade() {
                let book = Self(book);
                book.change(&host_id, |statuses| work(&book, statuses, &host_id));
            }
        }
    }
}

fn is_waiting(state: SshHostConnectionState) -> bool {
    matches!(
        state,
        SshHostConnectionState::Connecting | SshHostConnectionState::Reconnecting
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde::Deserialize;
    use serde_json::json;
    use tokio::time::Instant;

    #[derive(Deserialize)]
    #[serde(tag = "do", rename_all = "camelCase")]
    enum Step {
        Set {
            host: String,
            state: SshHostConnectionState,
            detail: Option<String>,
        },
        NoteLink {
            host: String,
            state: SshHostConnectionState,
            detail: Option<String>,
        },
        Remove {
            host: String,
        },
        Dispose,
        Advance {
            ms: u64,
        },
    }

    #[tokio::test(start_paused = true)]
    async fn shows_what_the_original_shows() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "host-status") {
            let started = Instant::now();
            let at = move || u64::try_from(started.elapsed().as_millis()).unwrap();
            let told = Arc::new(Mutex::new(Vec::new()));
            let shown: Arc<Mutex<Option<HostStatusBook>>> = Arc::default();
            let on_change: StatusListener = {
                let (told, shown) = (told.clone(), shown.clone());
                Arc::new(move |host| {
                    let status = lock(&shown).clone().unwrap().get(host);
                    lock(&told).push(json!({ "at": at(), "host": host, "status": status }));
                })
            };
            let unreachable_after = Duration::from_millis(case.argument(0));
            let clock: Clock = Arc::new(move || 1_000_000 + at());
            let book = HostStatusBook::new(clock, unreachable_after, on_change);
            *lock(&shown) = Some(book.clone());
            for step in case.argument::<Vec<Step>>(1) {
                match step {
                    Step::Set {
                        host,
                        state,
                        detail,
                    } => book.set(&host, state, detail.as_deref()),
                    Step::NoteLink {
                        host,
                        state,
                        detail,
                    } => book.note_link(&host, state, detail.as_deref()),
                    Step::Remove { host } => book.remove(&host),
                    Step::Dispose => book.dispose(),
                    Step::Advance { ms } => {
                        for _ in 0..ms {
                            tokio::time::advance(Duration::from_millis(1)).await;
                            tokio::task::yield_now().await;
                        }
                    }
                }
            }
            let told = lock(&told).clone();
            case.assert_returns(&json!({ "told": told, "left": [book.get("a"), book.get("b")] }));
            book.dispose();
            lock(&shown).take();
        }
    }
}
