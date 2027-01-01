//! Every host's link as one pty host transport: a spawn goes to the host it names, and all that follows goes to
//! wherever that PTY or session lives.
//!
//! It remembers which host holds which PTY and session, and forgets them when a session ends, is lost or its
//! host is removed. Focus and tap commands go to every host, and a host added later is told them first.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use serde_json::{Value, json};
use tokio::runtime::Handle;

use super::RendererPort;
use super::host_unreachable::{HOST_NOT_CONNECTED_SENTENCE, HostUnreachableError};
use super::remote_link::{LinkOutput, Rejoined, RemoteLink, RemoteLinkOptions};
use crate::connection::{Awaited, Outbox, event, run_to_end};
use crate::error::RemoteError;
use crate::lock;
use crate::protocol::frame_codec::FrameTooLargeError;
use crate::protocol::messages::{
    HelperSessionRecord, PtyCommand, PtyEvent, RemoteSessionRoute, count,
};

/// Where a command of the pty host goes when hosts are connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandRoute {
    /// The router's own, never a host's.
    Router,
    /// Every host and the local core.
    EveryHost,
    /// The session's host, and the local core as well.
    CoreAndSession,
    ByPty,
    BySession,
    /// The local core only.
    Core,
}

/// Where a request of the pty host goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestRoute {
    Router,
    /// The host it names, or the local core when it names none.
    Spawn,
    ByPty,
    BySession,
    Core,
}

/// The two route tables, which the crate that routes between the core and the hosts keeps.
#[derive(Clone, Copy)]
pub struct Routes {
    /// `commandRoute`, by the command's `type`.
    pub command: fn(&str) -> Option<CommandRoute>,
    /// `requestRoute`, by the method.
    pub request: fn(&str) -> Option<RequestRoute>,
}

/// What the hub tells its owner.
#[derive(Debug, Clone, PartialEq)]
pub enum HubOutput {
    /// An event of a host's pty host, or `remoteLink` and `remoteSessions`, which the hub makes.
    Event(PtyEvent),
    /// A session ended, or is no longer reached from here.
    SessionEnded(String),
    /// A line of a host's link for the log.
    Log { host_id: String, line: String },
}

pub type HubListener = Arc<dyn Fn(HubOutput) + Send + Sync>;

/// `UnsupportedOnHostError`: the request means nothing for a host, or its session is on none.
pub const UNSUPPORTED_ON_HOST_ERROR_NAME: &str = "UnsupportedOnHostError";

/// What leaves the hub, in order.
enum Output {
    Tell(HubOutput),
    /// Forget an exited PTY. Its exit is told first, so whoever hears it still finds the PTY here.
    ForgetExited {
        pty_id: u64,
        session_id: Option<String>,
    },
}

#[derive(Default)]
struct State {
    links: IndexMap<String, RemoteLink>,
    /// Each PTY's host, until its exit. It outlives a removed session, whose kill can still be on its way.
    pty_hosts: HashMap<u64, String>,
    /// In the order they were routed, which is the order they are forgotten in.
    session_hosts: IndexMap<String, String>,
    session_ptys: HashMap<String, u64>,
    /// Starts the host has not answered. The routes of their sessions outlive a `removeSession` until the answer.
    unanswered_spawns: HashSet<u64>,
    ports: IndexMap<u64, Arc<dyn RendererPort>>,
    renderer_focus: IndexMap<u64, Vec<String>>,
    tapped: Vec<String>,
    outputs: Vec<Output>,
}

impl State {
    fn tell(&mut self, output: HubOutput) {
        self.outputs.push(Output::Tell(output));
    }

    fn route(&mut self, host_id: &str, session: &RemoteSessionRoute) {
        self.pty_hosts.insert(session.pty_id, host_id.to_owned());
        self.session_hosts
            .insert(session.session_id.clone(), host_id.to_owned());
        self.session_ptys
            .insert(session.session_id.clone(), session.pty_id);
    }

    fn forget_pty(&mut self, session: &RemoteSessionRoute) {
        self.pty_hosts.remove(&session.pty_id);
        self.drop_session_route(&session.session_id);
    }

    fn forget_session(&mut self, session_id: &str) {
        if let Some(pty_id) = self.session_ptys.get(session_id) {
            self.pty_hosts.remove(pty_id);
        }
        self.drop_session_route(session_id);
    }

    fn drop_session_route(&mut self, session_id: &str) {
        self.session_hosts.shift_remove(session_id);
        self.session_ptys.remove(session_id);
        self.tell(HubOutput::SessionEnded(session_id.to_owned()));
    }

    /// The session is removed. Its PTY keeps its route, or a kill that follows would reach no host and the agent would
    /// run on. While the start is unanswered the session keeps its own too: the host may hold nothing of it to
    /// remove yet, and the app sends the `removeSession` again after the answer.
    fn note_removed(&mut self, session_id: &str) {
        let pty_id = self.session_ptys.get(session_id);
        if !pty_id.is_some_and(|pty_id| self.unanswered_spawns.contains(pty_id)) {
            self.drop_session_route(session_id);
        }
    }

    fn link_of_pty(&self, pty_id: Option<u64>) -> Option<RemoteLink> {
        self.links.get(self.pty_hosts.get(&pty_id?)?).cloned()
    }

    fn link_of_session(&self, session_id: Option<&str>) -> Option<RemoteLink> {
        self.links
            .get(self.session_hosts.get(session_id?)?)
            .cloned()
    }

    /// Give a link that was not started yet what every host was told before it.
    fn tell_all_so_far(&self, link: &RemoteLink) {
        for (renderer_id, port) in &self.ports {
            link.hold_renderer_port(*renderer_id, Arc::clone(port));
        }
        let focus = self.renderer_focus.iter().map(|(renderer_id, session_ids)| {
            json!({ "type": "setRendererFocus", "rendererId": renderer_id, "sessionIds": session_ids })
        });
        let tapped = (!self.tapped.is_empty())
            .then(|| json!({ "type": "setTapped", "sessionIds": self.tapped }));
        for command in focus.chain(tapped) {
            // These are lists of session ids. A link that is down keeps them until it is up. It fails only for a list of
            // thousands, which no frame holds.
            let _ = link.post(PtyCommand(event(command).0));
        }
    }

    fn on_link_output(&mut self, host_id: &str, output: LinkOutput) {
        let sessions_event = |lost: &[String], adoptable: &[HelperSessionRecord]| {
            HubOutput::Event(event(json!({
                "type": "remoteSessions",
                "hostId": host_id,
                "lost": lost,
                "adoptable": adoptable,
            })))
        };
        match output {
            LinkOutput::Event(event) => {
                let exited = (event.kind() == "exit")
                    .then(|| event.count("ptyId"))
                    .flatten();
                let session_id = event.text("sessionId").map(str::to_owned);
                self.tell(HubOutput::Event(event));
                let forget = |pty_id| Output::ForgetExited { pty_id, session_id };
                self.outputs.extend(exited.map(forget));
            }
            LinkOutput::State { state, detail } => self.tell(HubOutput::Event(event(json!({
                "type": "remoteLink",
                "hostId": host_id,
                "state": state.as_str(),
                "detail": detail,
            })))),
            LinkOutput::SessionsLost(session_ids) => {
                for session_id in &session_ids {
                    self.forget_session(session_id);
                }
                self.tell(sessions_event(&session_ids, &[]));
            }
            LinkOutput::Adoptable(records) => self.tell(sessions_event(&[], &records)),
            LinkOutput::Log(line) => self.tell(HubOutput::Log {
                host_id: host_id.to_owned(),
                line,
            }),
            // The hub's owner acts on neither.
            LinkOutput::Gap(_) | LinkOutput::Snapshot(_) => {}
        }
    }

    /// Whether the session ended with the PTY. The late exit of one that was replaced does not end it.
    fn forget_exited(&mut self, pty_id: u64, session_id: &str) -> bool {
        self.pty_hosts.remove(&pty_id);
        self.session_ptys.get(session_id) == Some(&pty_id)
    }
}

struct Shared {
    state: Mutex<State>,
    outbox: Outbox<Output>,
    listener: HubListener,
    routes: Routes,
    runtime: Handle,
}

impl Shared {
    /// Change the state, then hand out what came of it. The change calls no link that was started.
    fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let given = {
            let mut state = lock(&self.state);
            let given = change(&mut state);
            self.outbox.add(state.outputs.drain(..));
            given
        };
        self.outbox.hand_out(|output| match output {
            Output::Tell(output) => (self.listener)(output),
            Output::ForgetExited { pty_id, session_id } => {
                let session_id = session_id.unwrap_or_default();
                let has_ended = lock(&self.state).forget_exited(pty_id, &session_id);
                if has_ended {
                    (self.listener)(HubOutput::SessionEnded(session_id));
                }
            }
        });
        given
    }
}

/// The links of every connected host. A clone is the same hub.
#[derive(Clone)]
pub struct LinkHub(Arc<Shared>);

impl LinkHub {
    /// A hub with no host. It needs a Tokio runtime, and runs in the one it is made in.
    ///
    /// The listener hears everything in order, one at a time and with no lock held, so it may call back in.
    #[must_use]
    pub fn new(routes: Routes, listener: HubListener) -> Self {
        Self(Arc::new(Shared {
            state: Mutex::default(),
            outbox: Outbox::default(),
            listener,
            routes,
            runtime: Handle::current(),
        }))
    }

    /// Dial a host. One already dialing or connected keeps its link and its routes, and dials again now.
    /// `sessions` are the PTYs the app already holds there.
    pub fn add_host(
        &self,
        host_id: &str,
        options: RemoteLinkOptions,
        sessions: &[RemoteSessionRoute],
    ) -> RemoteLink {
        let hub: Weak<Shared> = Arc::downgrade(&self.0);
        let id = host_id.to_owned();
        let (link, new_ports) = self.0.with(|state| {
            if let Some(existing) = state.links.get(host_id) {
                return (existing.clone(), None);
            }
            for session in sessions {
                state.route(host_id, session);
            }
            let link = RemoteLink::new(
                options,
                Arc::new(move |output| {
                    if let Some(hub) = hub.upgrade() {
                        hub.with(|state| state.on_link_output(&id, output));
                    }
                }),
            );
            link.adopt_sessions(sessions.iter().cloned());
            state.tell_all_so_far(&link);
            state.links.insert(host_id.to_owned(), link.clone());
            (link, Some(state.ports.clone()))
        });
        let Some(ports) = new_ports else {
            link.redial_now();
            return link;
        };
        for (renderer_id, port) in &ports {
            link.listen_to_renderer_port(*renderer_id, port);
        }
        link.start();
        // Another thread may have removed the host before its link was started.
        if self.link_of(host_id).is_none() {
            link.stop();
        }
        link
    }

    /// Take back sessions a host kept running while the app was closed.
    ///
    /// It goes on when nobody awaits it, so no route is left to a session the host did not give back.
    ///
    /// # Errors
    /// When the host is not connected here, or did not say what it holds.
    pub fn adopt(
        &self,
        host_id: &str,
        sessions: Vec<RemoteSessionRoute>,
    ) -> Awaited<Vec<Rejoined>> {
        let answer = self
            .0
            .with(|state| {
                let link = state.links.get(host_id).cloned()?;
                for session in &sessions {
                    state.route(host_id, session);
                }
                Some(link)
            })
            .map(|link| link.rejoin_sessions(sessions.clone()))
            .ok_or_else(|| HostUnreachableError::new(host_id, HOST_NOT_CONNECTED_SENTENCE, None));
        let hub = Arc::clone(&self.0);
        run_to_end(&self.0.runtime, async move {
            let outcomes = answer?.await;
            let was_taken = |session: &RemoteSessionRoute| {
                let outcome = outcomes.iter().flatten();
                outcome
                    .clone()
                    .find(|outcome| outcome.session_id == session.session_id)
                    .is_some_and(|outcome| outcome.rejoined)
            };
            hub.with(|state| {
                for session in sessions.iter().filter(|session| !was_taken(session)) {
                    state.forget_pty(session);
                }
            });
            outcomes
        })
    }

    /// Let go of a host and forget what it holds. Its agents keep running there.
    pub fn remove_host(&self, host_id: &str) {
        let Some(link) = self.link_of(host_id) else {
            return;
        };
        link.stop();
        self.0.with(|state| {
            state.links.shift_remove(host_id);
            state.pty_hosts.retain(|_, owner| owner != host_id);
            let sessions: Vec<String> = state
                .session_hosts
                .iter()
                .filter(|(_, owner)| *owner == host_id)
                .map(|(session_id, _)| session_id.clone())
                .collect();
            for session_id in sessions {
                state.drop_session_route(&session_id);
            }
        });
    }

    #[must_use]
    pub fn link_of(&self, host_id: &str) -> Option<RemoteLink> {
        lock(&self.0.state).links.get(host_id).cloned()
    }

    #[must_use]
    pub fn host_of_session(&self, session_id: &str) -> Option<String> {
        lock(&self.0.state).session_hosts.get(session_id).cloned()
    }

    /// Whether the session's PTY runs on a host.
    #[must_use]
    pub fn has_live_pty(&self, session_id: &str) -> bool {
        let state = lock(&self.0.state);
        let pty_id = state.session_ptys.get(session_id);
        pty_id.is_some_and(|pty_id| state.pty_hosts.contains_key(pty_id))
    }

    /// Whether the command's PTY or session is on a host.
    #[must_use]
    pub fn owns_command(&self, command: &PtyCommand) -> bool {
        self.link_for_command(command).is_some()
    }

    /// Whether the request names a host, or its PTY or session is on one.
    #[must_use]
    pub fn owns_request(&self, method: &str, params: &Value) -> bool {
        if (self.0.routes.request)(method) == Some(RequestRoute::Spawn) {
            return params.get("hostId").is_some();
        }
        self.link_for_request(method, params).is_some()
    }

    /// Show every host's terminals in a window, those of hosts added later too.
    pub fn attach_renderer_port(&self, renderer_id: u64, port: &Arc<dyn RendererPort>) {
        let links = self.0.with(|state| {
            state.ports.insert(renderer_id, Arc::clone(port));
            state.links.values().cloned().collect::<Vec<_>>()
        });
        for link in links {
            link.attach_renderer_port(renderer_id, Arc::clone(port));
        }
    }

    /// Send a command to wherever it belongs. One for a PTY or session on no host is dropped.
    ///
    /// # Errors
    /// When the command does not fit a frame.
    pub fn post(&self, command: &PtyCommand) -> Result<(), FrameTooLargeError> {
        match (self.0.routes.command)(command.kind()) {
            Some(CommandRoute::EveryHost) => {
                for link in self.0.with(|state| note_for_every_host(state, command)) {
                    link.post(command.clone())?;
                }
            }
            Some(CommandRoute::Core | CommandRoute::Router) => {}
            _ => {
                if let Some(link) = self.link_for_command(command) {
                    link.post(command.clone())?;
                }
                if command.kind() == "removeSession"
                    && let Some(session_id) = command.text("sessionId")
                {
                    self.0.with(|state| state.note_removed(session_id));
                }
            }
        }
        Ok(())
    }

    /// Ask wherever the request belongs. It goes out in this call. Awaiting it only waits for the answer.
    pub fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> Awaited<Option<Value>> {
        match method {
            "spawn" => self.spawn(params, timeout),
            "ping" => Awaited::ready(Ok(Some("pong".into()))),
            _ => match self.link_for_request(method, &params) {
                Some(link) => link.request(method, params, timeout),
                None => Awaited::ready(Err(RemoteError::named(
                    UNSUPPORTED_ON_HOST_ERROR_NAME,
                    format!("{method} is not available on a remote host"),
                ))),
            },
        }
    }

    /// The app quits: every link lets go, and the hosts' agents keep running.
    pub fn shutdown(&self) {
        let links: Vec<RemoteLink> = lock(&self.0.state).links.values().cloned().collect();
        for link in links {
            link.shutdown();
        }
    }

    /// Start a PTY on the host the params name.
    ///
    /// A start that gave no answer can still be running there, so the host is told to end it. That happens when
    /// nobody awaits the start any more too.
    fn spawn(&self, params: Value, timeout: Option<Duration>) -> Awaited<Option<Value>> {
        let host_id = params
            .get("hostId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let session = RemoteSessionRoute {
            session_id: params
                .get("sessionId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            pty_id: params.get("ptyId").and_then(count).unwrap_or_default(),
        };
        let link = self.0.with(|state| {
            let link = state.links.get(host_id).cloned()?;
            state.route(host_id, &session);
            state.unanswered_spawns.insert(session.pty_id);
            Some(link)
        });
        let Some(link) = link else {
            let message = if host_id.is_empty() {
                "a spawn that names no host reached the link hub"
            } else {
                HOST_NOT_CONNECTED_SENTENCE
            };
            return Awaited::ready(Err(HostUnreachableError::new(host_id, message, None).into()));
        };
        let answer = link.request("spawn", params, timeout);
        let hub = Arc::clone(&self.0);
        run_to_end(&self.0.runtime, async move {
            let answer = answer.await;
            let started = answer.as_ref().map(|result| {
                let ok = result.as_ref().and_then(|result| result.get("ok"));
                ok == Some(&Value::Bool(true))
            });
            if started.is_err() {
                let kill = json!({ "type": "kill", "ptyId": session.pty_id });
                // It is a few bytes, which always fit.
                let _ = link.post(PtyCommand(event(kill).0));
            }
            hub.with(|state| {
                state.unanswered_spawns.remove(&session.pty_id);
                if started != Ok(true) {
                    state.forget_pty(&session);
                }
            });
            answer
        })
    }

    fn link_for_command(&self, command: &PtyCommand) -> Option<RemoteLink> {
        let state = lock(&self.0.state);
        match (self.0.routes.command)(command.kind())? {
            CommandRoute::ByPty => state.link_of_pty(command.count("ptyId")),
            CommandRoute::BySession | CommandRoute::CoreAndSession => {
                state.link_of_session(command.text("sessionId"))
            }
            CommandRoute::Router | CommandRoute::EveryHost | CommandRoute::Core => None,
        }
    }

    fn link_for_request(&self, method: &str, params: &Value) -> Option<RemoteLink> {
        let state = lock(&self.0.state);
        match (self.0.routes.request)(method)? {
            RequestRoute::ByPty => state.link_of_pty(params.get("ptyId").and_then(count)),
            RequestRoute::BySession => {
                state.link_of_session(params.get("sessionId").and_then(Value::as_str))
            }
            RequestRoute::Router | RequestRoute::Spawn | RequestRoute::Core => None,
        }
    }
}

/// Keep what a host added later has to be told, and give the links there are.
fn note_for_every_host(state: &mut State, command: &PtyCommand) -> Vec<RemoteLink> {
    let renderer_id = command.count("rendererId");
    match (command.kind(), renderer_id) {
        ("forgetRenderer", Some(renderer_id)) => {
            state.ports.shift_remove(&renderer_id);
            state.renderer_focus.shift_remove(&renderer_id);
        }
        ("setRendererFocus", Some(renderer_id)) => {
            state
                .renderer_focus
                .insert(renderer_id, command.texts("sessionIds"));
        }
        ("setTapped", _) => state.tapped = command.texts("sessionIds"),
        _ => {}
    }
    state.links.values().cloned().collect()
}
