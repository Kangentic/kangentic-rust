//! `src/main/remote/host-router.ts`: which of this computer's terminals and the hosts' links gets a command or
//! a request of the pty host.

use std::sync::{Arc, Weak};
use std::time::Duration;

use kangentic_remote_link::Later;
use kangentic_remote_link::connection::{Clock, Connect};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::RendererPort;
use kangentic_remote_link::link::host_unreachable::{
    HOST_NOT_CONNECTED_SENTENCE, HostUnreachableError,
};
use kangentic_remote_link::link::link_hub::{CommandRoute, HubOutput, LinkHub};
use kangentic_remote_link::link::port_forward::{
    ForwardNotice, PortForwarder, PortForwarderOptions,
};
use kangentic_remote_link::link::remote_link::{
    Reconnect, RemoteLink, RemoteLinkIdentity, RemoteLinkOptions, RemoteLinkState,
};
use kangentic_remote_link::link::ssh_connection::open_ssh_stream;
use kangentic_remote_link::link::ssh_run::SshTarget;
use kangentic_remote_link::process::{ProgramEnv, ProgramStarter};
use kangentic_remote_link::protocol::frame_codec::FrameTooLargeError;
use kangentic_remote_link::protocol::messages::{
    HelperMethod, ListeningPortsResult, PtyCommand, PtyEvent, RemoteHostConnection,
    RemoteHostRequest,
};
use kangentic_shared_domain::js::first_units;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::Log;
use crate::hosting::host_routes::{ROUTES, command_route};

/// What a request gave. `None` when it gives nothing.
type Answer = Result<Option<Value>, RemoteError>;

/// This computer's own terminals, `PtyHostCore`.
pub trait RoutedCore: Send + Sync {
    fn handle_command(&self, command: &PtyCommand);
    /// Starts on the request now. Waiting only takes the answer.
    fn handle_request(&self, method: &str, params: Value) -> Later<Answer>;
    fn attach_renderer_port(&self, renderer_id: u64, port: &Arc<dyn RendererPort>);
    /// An agent on a host is at work or not, which keeps this computer's pty host awake.
    fn note_remote_activity(&self, session_id: &str, activity: &str);
    fn note_remote_session_ended(&self, session_id: &str);
    fn live_child_count(&self) -> usize;
}

pub type EmitEvent = Arc<dyn Fn(PtyEvent) + Send + Sync>;
/// How a host is dialed.
pub type ConnectTo = Arc<dyn Fn(&RemoteHostConnection) -> Connect + Send + Sync>;
/// `HostHandledErrors.report`: tells the app of an error that was handled here, once for each code.
pub type ReportHandled = Arc<dyn Fn(&'static str, &RemoteError) + Send + Sync>;

pub struct HostRouterOptions {
    pub core: Arc<dyn RoutedCore>,
    pub emit: EmitEvent,
    pub connect_to: ConnectTo,
    pub log: Log,
    pub report_handled: ReportHandled,
    pub reconnect: Reconnect,
    pub clock: Clock,
    /// Starts the `ssh` of each forwarded port.
    pub programs: Arc<dyn ProgramStarter>,
    pub env: ProgramEnv,
}

/// `sshConnectionFor`: dial with `ssh`.
#[must_use]
pub fn ssh_connection(programs: Arc<dyn ProgramStarter>, env: ProgramEnv) -> ConnectTo {
    Arc::new(move |connection| {
        let (programs, env) = (programs.clone(), env.clone());
        let target = target_of(connection);
        let remote_command = connection.remote_command.clone();
        Arc::new(move || {
            let stream = open_ssh_stream(&*programs, &target, &remote_command, &env);
            Box::pin(std::future::ready(Ok(stream)))
        })
    })
}

fn target_of(connection: &RemoteHostConnection) -> SshTarget {
    SshTarget {
        ssh_path: connection.ssh_path.clone(),
        args: connection.args.clone(),
    }
}

fn not_connected(host_id: &str) -> RemoteError {
    HostUnreachableError::new(host_id, HOST_NOT_CONNECTED_SENTENCE, None).into()
}

struct Shared {
    hub: LinkHub,
    forwarder: PortForwarder,
    core: Arc<dyn RoutedCore>,
    emit: EmitEvent,
    connect_to: ConnectTo,
    log: Log,
    reconnect: Reconnect,
    clock: Clock,
    boot_id: String,
}

impl Shared {
    fn hear(&self, output: HubOutput) {
        match output {
            HubOutput::Event(event) => {
                if event.kind() == "remoteLink"
                    && let (Some(host_id), Some(state)) =
                        (event.text("hostId"), event.text("state"))
                {
                    let is_up = state == RemoteLinkState::Connected.as_str();
                    self.forwarder.set_link_up(host_id, is_up);
                }
                (self.emit)(event);
            }
            HubOutput::SessionEnded(session_id) => self.core.note_remote_session_ended(&session_id),
            HubOutput::Log { host_id, line } => {
                (self.log)(&format!("[ssh {}] {line}", first_units(&host_id, 8)));
            }
        }
    }

    fn link_of(&self, host_id: &str) -> Result<RemoteLink, RemoteError> {
        self.hub
            .link_of(host_id)
            .ok_or_else(|| not_connected(host_id))
    }
}

async fn listening_ports(router: Weak<Shared>, host_id: String) -> Result<Vec<u16>, RemoteError> {
    let link = router
        .upgrade()
        .ok_or_else(|| not_connected(&host_id))?
        .link_of(&host_id)?;
    let answer = link
        .request_helper(HelperMethod::ListeningPorts, json!({}), None)
        .await?;
    let answer: ListeningPortsResult = serde_json::from_value(answer.unwrap_or_default())
        .map_err(|error| RemoteError::named("TypeError", error.to_string()))?;
    Ok(answer.ports)
}

/// Sends each message to the terminals here or to the host its terminal is on. A clone is the same router.
#[derive(Clone)]
pub struct HostRouter(Arc<Shared>);

impl HostRouter {
    /// It needs a Tokio runtime, and runs in the one it is made in.
    #[must_use]
    pub fn new(options: HostRouterOptions) -> Self {
        Self(Arc::new_cyclic(|router: &Weak<Shared>| {
            let listener = router.clone();
            let hub = LinkHub::new(
                ROUTES,
                Arc::new(move |output| {
                    if let Some(router) = listener.upgrade() {
                        router.hear(output);
                    }
                }),
            );
            let asker = router.clone();
            let (log, report_handled) = (options.log.clone(), options.report_handled);
            let forwarder = PortForwarder::new(PortForwarderOptions::new(
                Arc::new(move |host_id| Box::pin(listening_ports(asker.clone(), host_id))),
                options.programs,
                options.env,
                Arc::new(move |notice| match notice {
                    ForwardNotice::Log(line) => log(&format!("[forward] {line}")),
                    ForwardNotice::Handled { code, error } => report_handled(code, &error),
                }),
            ));
            Shared {
                hub,
                forwarder,
                core: options.core,
                emit: options.emit,
                connect_to: options.connect_to,
                log: options.log,
                reconnect: options.reconnect,
                clock: options.clock,
                boot_id: Uuid::new_v4().to_string(),
            }
        }))
    }

    /// Every host's link.
    #[must_use]
    pub fn hub(&self) -> &LinkHub {
        &self.0.hub
    }

    /// How many programs still run here. A host's are not this computer's to wait for.
    #[must_use]
    pub fn live_child_count(&self) -> usize {
        self.0.core.live_child_count()
    }

    pub fn attach_renderer_port(&self, renderer_id: u64, port: &Arc<dyn RendererPort>) {
        self.0.core.attach_renderer_port(renderer_id, port);
        self.0.hub.attach_renderer_port(renderer_id, port);
    }

    /// Send a command to wherever its terminal is.
    ///
    /// # Errors
    /// When it goes to a host and does not fit a frame.
    pub fn handle_command(&self, command: &PtyCommand) -> Result<(), FrameTooLargeError> {
        let Shared { hub, core, .. } = &*self.0;
        if let Some(CommandRoute::EveryHost | CommandRoute::CoreAndSession) =
            command_route(command.kind())
        {
            core.handle_command(command);
            return hub.post(command);
        }
        if !hub.owns_command(command) {
            core.handle_command(command);
            return Ok(());
        }
        hub.post(command)?;
        if command.kind() == "setActivity"
            && let (Some(session_id), Some(activity)) =
                (command.text("sessionId"), command.text("activity"))
            && hub.has_live_pty(session_id)
        {
            core.note_remote_activity(session_id, activity);
        }
        Ok(())
    }

    /// Ask wherever the request belongs. It goes out in this call. Waiting only takes the answer.
    pub fn handle_request(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> Later<Answer> {
        if method == "remote" {
            return match serde_json::from_value(params) {
                Ok(request) => self.remote(request),
                Err(error) => {
                    let error = RemoteError::new(format!("unknown remote operation: {error}"));
                    Box::pin(std::future::ready(Err(error)))
                }
            };
        }
        if self.0.hub.owns_request(method, &params) {
            return Box::pin(self.0.hub.request(method, params, timeout));
        }
        self.0.core.handle_request(method, params)
    }

    /// `handleRemote`: what the app asks of the links themselves, by [`RemoteHostRequest`].
    pub fn remote(&self, request: RemoteHostRequest) -> Later<Answer> {
        let ready = |answer: Answer| -> Later<Answer> { Box::pin(std::future::ready(answer)) };
        let done = || ready(Ok(Some(json!({ "ok": true }))));
        let Shared { hub, forwarder, .. } = &*self.0;
        match request {
            RemoteHostRequest::AddHost {
                host_id,
                connection,
                sessions,
            } => {
                let identity = RemoteLinkIdentity {
                    install_id: connection.install_id.clone(),
                    boot_id: self.0.boot_id.clone(),
                    label: connection.label.clone(),
                };
                let connect = (self.0.connect_to)(&connection);
                let mut options = RemoteLinkOptions::new(identity, connect, self.0.clock.clone());
                options.reconnect = self.0.reconnect;
                hub.add_host(&host_id, options, &sessions.unwrap_or_default());
                forwarder.add_host(&host_id, target_of(&connection));
                done()
            }
            RemoteHostRequest::RemoveHost { host_id } => {
                forwarder.remove_host(&host_id);
                hub.remove_host(&host_id);
                done()
            }
            RemoteHostRequest::Adopt { host_id, sessions } => {
                let taken = hub.adopt(&host_id, sessions);
                Box::pin(async move {
                    let taken = taken.await?.into_iter();
                    let shown = taken.map(
                        |session| json!({ "sessionId": session.session_id, "rejoined": session.rejoined }),
                    );
                    Ok(Some(shown.collect()))
                })
            }
            RemoteHostRequest::SetForwards { host_id, ports } => {
                forwarder.set_ports(&host_id, &ports);
                done()
            }
            RemoteHostRequest::ListForwards { host_id } => {
                ready(Ok(Some(json!(forwarder.list(&host_id)))))
            }
            RemoteHostRequest::Helper {
                host_id,
                method,
                params,
                raw,
                timeout_ms,
            } => {
                let link = match self.0.link_of(&host_id) {
                    Ok(link) => link,
                    Err(error) => return ready(Err(error)),
                };
                let Some(method) = HelperMethod::from_name(&method) else {
                    return ready(Err(RemoteError::new(format!(
                        "unknown helper method: {method}"
                    ))));
                };
                let timeout = timeout_ms.map(Duration::from_millis);
                Box::pin(match raw {
                    Some(raw) => link.request_helper_raw(method, params, raw.into(), timeout),
                    None => link.request_helper(method, params, timeout),
                })
            }
        }
    }

    /// The app quits: the terminals here end, and the hosts' agents keep running.
    pub fn begin_shutdown(&self) {
        let shutdown = [("type".to_owned(), "shutdown".into())];
        self.0
            .core
            .handle_command(&PtyCommand(shutdown.into_iter().collect()));
        self.0.hub.shutdown();
        self.0.forwarder.dispose();
    }
}

#[cfg(test)]
mod tests;
