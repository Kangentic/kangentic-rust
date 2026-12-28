//! Makes a dev server on a host answer on this computer's own port: one `ssh -N -L` per port.
//!
//! A port is forwarded once something listens on it on the host, and tried again when its `ssh` ends.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::js::first_units;
use tokio::net::TcpListener;
use tokio::runtime::Handle;
use tokio::time::{Instant, sleep};

use super::remote_link::is_link_drop;
use super::ssh_connection::how_it_ended;
use super::ssh_run::SshTarget;
use crate::connection::Outbox;
use crate::error::RemoteError;
use crate::process::{
    ProgramEnv, ProgramEvent, ProgramInput, ProgramStart, ProgramStarter, ProgramStop,
    RunningProgram, StopMode,
};
use crate::protocol::messages::{PortForwardState, PortForwardStatus};
use crate::text::Complaints;
use crate::{Later, lock};

/// How much of what `ssh` prints on its error output is kept, in UTF-16 units.
const ERROR_TAIL_UNITS: usize = 2048;
const READY_TIMEOUT: Duration = Duration::from_millis(15_000);
const READY_PROBE: Duration = Duration::from_millis(150);
/// The shortest a timer waits, as `setTimeout(work, 0)` does.
const SOON: Duration = Duration::from_millis(1);

/// Asks a host which ports something listens on there.
pub type RequestListening =
    Arc<dyn Fn(String) -> Later<Result<Vec<u16>, RemoteError>> + Send + Sync>;

/// Whether something on this computer holds a port.
pub type PortProbe = Arc<dyn Fn(u16) -> Later<bool> + Send + Sync>;

/// Something to write down.
#[derive(Debug, Clone, PartialEq)]
pub enum ForwardNotice {
    Log(String),
    /// An error that was handled here and is worth a report, with the code it goes by.
    Handled {
        code: &'static str,
        error: RemoteError,
    },
}

pub type ForwardListener = Arc<dyn Fn(ForwardNotice) + Send + Sync>;

pub struct PortForwarderOptions {
    pub request_listening: RequestListening,
    pub programs: Arc<dyn ProgramStarter>,
    pub env: ProgramEnv,
    pub is_local_port_bound: PortProbe,
    pub listener: ForwardListener,
    /// How long to wait before the host is asked again.
    pub poll: Duration,
    /// The first wait after a failure. Each one after it is twice as long, up to `retry_max`.
    pub retry_initial: Duration,
    pub retry_max: Duration,
}

impl PortForwarderOptions {
    #[must_use]
    pub fn new(
        request_listening: RequestListening,
        programs: Arc<dyn ProgramStarter>,
        env: ProgramEnv,
        listener: ForwardListener,
    ) -> Self {
        Self {
            request_listening,
            programs,
            env,
            is_local_port_bound: Arc::new(|port| Box::pin(is_local_port_bound(port))),
            listener,
            poll: Duration::from_millis(2000),
            retry_initial: Duration::from_millis(2000),
            retry_max: Duration::from_millis(30_000),
        }
    }
}

/// Try to listen on the port, on this computer only.
pub async fn is_local_port_bound(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).await.is_err()
}

/// The link's own options and key, no command, and the port. `localhost` is the host's.
#[must_use]
pub fn forward_arguments(connection_args: &[String], port: u16) -> Vec<String> {
    let forward = format!("127.0.0.1:{port}:localhost:{port}");
    let added = ["-N", "-o", "ExitOnForwardFailure=yes", "-L", &forward].map(str::to_owned);
    let (destination, options) = connection_args.split_last().unzip();
    let options = options.unwrap_or_default().iter().cloned();
    options.chain(added).chain(destination.cloned()).collect()
}

/// Tells one thing apart from another that took its place.
type Key = u64;

struct Forward {
    key: Key,
    state: PortForwardState,
    detail: Option<String>,
    child: Option<Child>,
    retry: Duration,
}

struct Child {
    key: Key,
    stop: Arc<dyn ProgramStop>,
}

struct Host {
    key: Key,
    target: SshTarget,
    link_up: bool,
    forwards: IndexMap<u16, Forward>,
    poll_timer: Option<Key>,
    polling: bool,
}

impl Host {
    fn forward(&mut self, key: Key) -> Option<(u16, &mut Forward)> {
        self.forwards
            .iter_mut()
            .find(|(_, forward)| forward.key == key)
            .map(|(port, forward)| (*port, forward))
    }
}

#[derive(Default)]
struct State {
    hosts: IndexMap<String, Host>,
    wanted: HashMap<String, Vec<u16>>,
    last_key: Key,
}

impl State {
    fn new_key(&mut self) -> Key {
        self.last_key += 1;
        self.last_key
    }

    /// The forward with this key, unless it was dropped meanwhile.
    fn forward(&mut self, host_id: &str, key: Key) -> Option<(u16, &mut Forward)> {
        self.hosts.get_mut(host_id)?.forward(key)
    }

    /// The forward, while this `ssh` is still the one that carries it.
    fn carried_by(&mut self, host_id: &str, key: Key, child: Key) -> Option<&mut Forward> {
        let (_, forward) = self.forward(host_id, key)?;
        forward
            .child
            .as_ref()
            .is_some_and(|carrying| carrying.key == child)
            .then_some(forward)
    }
}

type Stops = Vec<Arc<dyn ProgramStop>>;

fn stop_all(stops: Stops, mode: StopMode) {
    for stop in stops {
        stop.stop(mode);
    }
}

/// Forwards the ports of every host. It needs a Tokio runtime.
pub struct PortForwarder(Arc<Shared>);

struct Shared {
    options: PortForwarderOptions,
    runtime: Handle,
    state: Mutex<State>,
    notices: Outbox<ForwardNotice>,
}

impl PortForwarder {
    /// Must be called in a Tokio runtime.
    #[must_use]
    pub fn new(options: PortForwarderOptions) -> Self {
        Self(Arc::new(Shared {
            options,
            runtime: Handle::current(),
            state: Mutex::default(),
            notices: Outbox::default(),
        }))
    }

    /// A host that is there already gets its new way in, which the next `ssh` takes.
    pub fn add_host(&self, host_id: &str, target: SshTarget) {
        let mut state = lock(&self.0.state);
        if let Some(existing) = state.hosts.get_mut(host_id) {
            existing.target = target;
            return;
        }
        let host = Host {
            key: state.new_key(),
            target,
            link_up: false,
            forwards: IndexMap::new(),
            poll_timer: None,
            polling: false,
        };
        state.hosts.insert(host_id.to_owned(), host);
        // Its link is down, so nothing is asked and nothing was running.
        self.0.apply_ports(&mut state, host_id);
    }

    pub fn remove_host(&self, host_id: &str) {
        let removed = {
            let mut state = lock(&self.0.state);
            state.wanted.remove(host_id);
            state.hosts.shift_remove(host_id)
        };
        if let Some(host) = removed {
            stop_all(running(host.forwards.into_values()), StopMode::Tree);
        }
    }

    /// The link to a host came up or went down. A running forward has an `ssh` of its own and stays.
    pub fn set_link_up(&self, host_id: &str, is_up: bool) {
        let mut state = lock(&self.0.state);
        let Some(host) = state.hosts.get_mut(host_id) else {
            return;
        };
        host.link_up = is_up;
        self.0.schedule_poll(&mut state, host_id, SOON);
    }

    /// The full set of ports that should reach this computer. A host that is not there yet gets it later.
    pub fn set_ports(&self, host_id: &str, ports: &[u16]) {
        let stops = {
            let mut state = lock(&self.0.state);
            state.wanted.insert(host_id.to_owned(), ports.to_vec());
            self.0.apply_ports(&mut state, host_id)
        };
        stop_all(stops, StopMode::Tree);
    }

    #[must_use]
    pub fn list(&self, host_id: &str) -> Vec<PortForwardStatus> {
        let state = lock(&self.0.state);
        let forwards = state.hosts.get(host_id).map(|host| &host.forwards);
        let mut list: Vec<_> = forwards
            .into_iter()
            .flatten()
            .map(|(port, forward)| PortForwardStatus {
                port: *port,
                state: forward.state,
                detail: forward.detail.clone().filter(|detail| !detail.is_empty()),
            })
            .collect();
        list.sort_by_key(|status| status.port);
        list
    }

    /// End every forward now. The ports a host was wanted with stay known.
    pub fn dispose(&self) {
        let hosts = std::mem::take(&mut lock(&self.0.state).hosts);
        let forwards = hosts
            .into_values()
            .flat_map(|host| host.forwards.into_values());
        stop_all(running(forwards), StopMode::TreeNow);
    }
}

fn running(forwards: impl Iterator<Item = Forward>) -> Stops {
    forwards
        .filter_map(|forward| forward.child.map(|child| child.stop))
        .collect()
}

impl Shared {
    fn hand_out(&self) {
        self.notices
            .hand_out(|notice| (self.options.listener)(notice));
    }

    /// Take up the wanted ports, and give back what has to be stopped for it.
    fn apply_ports(self: &Arc<Self>, state: &mut State, host_id: &str) -> Stops {
        let Some(wanted) = state.wanted.get(host_id) else {
            return Stops::new();
        };
        let wanted: IndexSet<u16> = wanted.iter().copied().filter(|port| *port > 0).collect();
        let mut last_key = state.last_key;
        let Some(host) = state.hosts.get_mut(host_id) else {
            return Stops::new();
        };
        let (kept, dropped): (IndexMap<_, _>, IndexMap<_, _>) = std::mem::take(&mut host.forwards)
            .into_iter()
            .partition(|(port, _)| wanted.contains(port));
        host.forwards = kept;
        for port in wanted {
            host.forwards.entry(port).or_insert_with(|| {
                last_key += 1;
                Forward {
                    key: last_key,
                    state: PortForwardState::Waiting,
                    detail: None,
                    child: None,
                    retry: self.options.retry_initial,
                }
            });
        }
        state.last_key = last_key;
        self.schedule_poll(state, host_id, SOON);
        running(dropped.into_values())
    }

    fn schedule_poll(self: &Arc<Self>, state: &mut State, host_id: &str, delay: Duration) {
        let timer = state.new_key();
        let Some(host) = state.hosts.get_mut(host_id) else {
            return;
        };
        if host.poll_timer.is_some() || host.polling || !host.link_up {
            return;
        }
        let waits = |forward: &Forward| {
            forward.state == PortForwardState::Waiting && forward.child.is_none()
        };
        if !host.forwards.values().any(waits) {
            return;
        }
        host.poll_timer = Some(timer);
        let (shared, host_id) = (Arc::clone(self), host_id.to_owned());
        self.runtime.spawn(async move {
            sleep(delay.max(SOON)).await;
            shared.poll(&host_id, timer).await;
        });
    }

    async fn poll(self: &Arc<Self>, host_id: &str, timer: Key) {
        let host_key = {
            let mut state = lock(&self.state);
            let host = state.hosts.get_mut(host_id);
            let Some(host) = host.filter(|host| host.poll_timer == Some(timer)) else {
                return;
            };
            host.poll_timer = None;
            if !host.link_up {
                return;
            }
            host.polling = true;
            host.key
        };
        match (self.options.request_listening)(host_id.to_owned()).await {
            Ok(listening) => self.start_listening(host_id, host_key, &listening).await,
            Err(error) => {
                let line = format!(
                    "could not list the ports listening on {}: {}",
                    first_units(host_id, 8),
                    error.message
                );
                if !is_link_drop(&error) {
                    let code = "port_forward_poll";
                    self.notices.add([ForwardNotice::Handled { code, error }]);
                }
                self.notices.add([ForwardNotice::Log(line)]);
            }
        }
        {
            let mut state = lock(&self.state);
            let host = state.hosts.get_mut(host_id);
            if let Some(host) = host.filter(|host| host.key == host_key) {
                host.polling = false;
            }
            self.schedule_poll(&mut state, host_id, self.options.poll);
        }
        self.hand_out();
    }

    /// Start `ssh` for each forward whose port something listens on now, one after another.
    async fn start_listening(self: &Arc<Self>, host_id: &str, host_key: Key, listening: &[u16]) {
        let keys: Vec<Key> = {
            let state = lock(&self.state);
            let host = state.hosts.get(host_id).filter(|host| host.key == host_key);
            let forwards = host.map(|host| host.forwards.values().map(|forward| forward.key));
            forwards.into_iter().flatten().collect()
        };
        for key in keys {
            let port = match lock(&self.state).forward(host_id, key) {
                Some((port, forward))
                    if forward.state == PortForwardState::Waiting && forward.child.is_none() =>
                {
                    port
                }
                _ => continue,
            };
            if listening.contains(&port) {
                self.start(host_id, key, port).await;
                self.hand_out();
            }
        }
    }

    async fn start(self: &Arc<Self>, host_id: &str, key: Key, port: u16) {
        let port_taken = (self.options.is_local_port_bound)(port).await;
        let target = {
            let mut state = lock(&self.state);
            // It can be dropped while its port was looked at.
            if state.forward(host_id, key).is_none() {
                return;
            }
            if port_taken {
                let detail = format!(
                    "Port {port} is already in use on this computer, so the host's server cannot be reached there."
                );
                self.fail(&mut state, host_id, key, detail);
                return;
            }
            let Some(host) = state.hosts.get(host_id) else {
                return;
            };
            host.target.clone()
        };
        let args = forward_arguments(&target.args, port);
        let started = self.options.programs.start(ProgramStart {
            reads_output: false,
            ..target.start(args, &self.options.env, ProgramInput::Closed)
        });
        let mut state = lock(&self.state);
        let program = match started {
            Ok(program) => program,
            Err(error) => {
                self.fail(&mut state, host_id, key, error.message);
                return;
            }
        };
        let child = state.new_key();
        let Some((_, forward)) = state.forward(host_id, key) else {
            // It was dropped while ssh started.
            drop(state);
            program.stop.stop(StopMode::Tree);
            return;
        };
        forward.child = Some(Child {
            key: child,
            stop: Arc::clone(&program.stop),
        });
        drop(state);
        let place = Place {
            shared: Arc::clone(self),
            host_id: host_id.to_owned(),
            forward: key,
            child,
        };
        self.runtime.spawn(place.clone().watch_until_ready(port));
        self.runtime.spawn(place.follow(program));
    }

    /// Note why a forward is not there, and try again later.
    fn fail(self: &Arc<Self>, state: &mut State, host_id: &str, key: Key, detail: String) {
        let Some((port, forward)) = state.forward(host_id, key) else {
            return;
        };
        let line = format!("forward of port {port} failed: {detail}");
        forward.state = PortForwardState::Blocked;
        forward.detail = Some(detail);
        let delay = forward.retry;
        forward.retry = (delay * 2).min(self.options.retry_max);
        self.notices.add([ForwardNotice::Log(line)]);
        let (shared, host_id) = (Arc::clone(self), host_id.to_owned());
        self.runtime.spawn(async move {
            sleep(delay).await;
            let mut state = lock(&shared.state);
            if let Some((_, forward)) = state.forward(&host_id, key) {
                forward.state = PortForwardState::Waiting;
                shared.schedule_poll(&mut state, &host_id, SOON);
            }
        });
    }
}

/// One `ssh` and the forward it carries.
#[derive(Clone)]
struct Place {
    shared: Arc<Shared>,
    host_id: String,
    forward: Key,
    child: Key,
}

impl Place {
    /// Look at the port on this computer until `ssh` has opened it.
    async fn watch_until_ready(self, port: u16) {
        let shared = &self.shared;
        let started_at = Instant::now();
        loop {
            sleep(READY_PROBE).await;
            if self.is_over() {
                return;
            }
            let is_open = (shared.options.is_local_port_bound)(port).await;
            let stops = {
                let mut state = lock(&shared.state);
                let Some(forward) = state.carried_by(&self.host_id, self.forward, self.child)
                else {
                    return;
                };
                if is_open {
                    forward.state = PortForwardState::Forwarding;
                    forward.detail = None;
                    forward.retry = shared.options.retry_initial;
                    return;
                }
                if started_at.elapsed() <= READY_TIMEOUT {
                    continue;
                }
                let child = forward.child.take();
                let detail = "ssh did not open the port in time.".to_owned();
                shared.fail(&mut state, &self.host_id, self.forward, detail);
                child.map(|child| child.stop).into_iter().collect()
            };
            stop_all(stops, StopMode::Tree);
            shared.hand_out();
            return;
        }
    }

    fn is_over(&self) -> bool {
        lock(&self.shared.state)
            .carried_by(&self.host_id, self.forward, self.child)
            .is_none()
    }

    /// Wait for `ssh` to end, and keep what it says about it.
    async fn follow(self, mut program: RunningProgram) {
        let mut complaints = Complaints::new(ERROR_TAIL_UNITS);
        let how = loop {
            match program.events.recv().await {
                Some(ProgramEvent::ErrorOutput(bytes)) => complaints.push(&bytes),
                Some(
                    ProgramEvent::Output(_)
                    | ProgramEvent::OutputEnded
                    | ProgramEvent::ErrorOutputEnded
                    | ProgramEvent::Exited(_),
                ) => {}
                Some(ProgramEvent::Closed(exit)) => break how_it_ended(&exit),
                Some(ProgramEvent::Failed(error)) => break error.message,
                None => break "ssh is gone".to_owned(),
            }
        };
        let shared = &self.shared;
        {
            let mut state = lock(&shared.state);
            let Some(forward) = state.carried_by(&self.host_id, self.forward, self.child) else {
                return;
            };
            forward.child = None;
            let detail = complaints.end().unwrap_or(how);
            shared.fail(&mut state, &self.host_id, self.forward, detail);
        }
        shared.hand_out();
    }
}
