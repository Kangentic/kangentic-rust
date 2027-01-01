//! When a host is connected, tried again and taken up, and what follows from each report of its link.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use futures_util::future::join_all;
use kangentic_agent_common::SharedAnswer;
use kangentic_error_reporting::handled_error_copy::{CaughtError, is_runtime_defect};
use kangentic_remote_link::Later;
use kangentic_remote_link::link::host_installer::{
    HostInstallError, HostInstallErrorCode, HostInstallStep,
};
use kangentic_remote_link::link::remote_link::RemoteLinkState;
use kangentic_shared_types::SshHostConnectionState;

use super::app_version;
use crate::error::{HOST_PROGRAM_MISSING_ERROR_NAME, HostError, Result};
use crate::files::host_assets::HOST_PROGRAM_MISMATCH_ERROR_NAME;
use crate::hosting::host_status::{HostStatusBook, REFUSAL_AFTER_HELLO};
use crate::hosting::port_forward_plan::PortForwardPlan;
use crate::hosting::program_update::{ProgramUpdater, Release};
use crate::hosting::remote_host_service::{ReadHostProgram, RemoteHostService};
use crate::report::{CONNECT_INSTALL_STAGE, ReportSource, Reporter};
use crate::sessions::host_agent_probe::SpawnAgentProbe;
use crate::ssh::connect_retry::{
    PROGRAM_MISSING_RETRY, connect_retry_delay, is_script_exit_code, is_transient_connect_failure,
};
use crate::ssh::ssh_host_admin::HostRows;
use crate::timers::Timers;
use crate::{Clock, Log, lock, share, short_id, start};

/// How long a version of the program lies unused on a host before it goes. Two computers can share an
/// account there, and neither may take the other's away.
const PRUNE_AFTER_DAYS: f64 = 30.0;

/// What the app does when something changed about a host.
pub trait HostEvents: Send + Sync {
    /// The host's row shows something else now.
    fn host_changed(&self, host_id: &str);
    /// `invalidateHostAgentList(hostId)`: the agents found on the host may be others now.
    fn agents_may_differ(&self, host_id: &str);
    /// The host is up for the first time in this run. Takes back what runs there, and ends once it has. A
    /// failure is its own to report.
    fn first_connected(&self, host_id: &str) -> Later<()>;
    /// The host is up again.
    fn reconnected(&self, host_id: &str) -> Later<()>;
}

/// The hosts on which nothing may start now.
#[derive(Clone, Default)]
pub(super) struct HeldHosts(Arc<Mutex<HashSet<String>>>);

impl HeldHosts {
    pub fn contains(&self, host_id: &str) -> bool {
        lock(&self.0).contains(host_id)
    }

    pub fn hold(&self, host_id: &str) -> Release {
        lock(&self.0).insert(host_id.to_owned());
        let (held, host_id) = (self.0.clone(), host_id.to_owned());
        Box::new(move || {
            lock(&held).remove(&host_id);
        })
    }
}

/// One try to connect a host.
#[derive(Clone, Copy, Default)]
struct Try {
    /// Counts from 0.
    number: u32,
    /// Whether another one follows by itself. A person who asks gets the answer of one.
    retries: bool,
    /// When these tries first found the host program missing.
    program_missing_since: Option<u64>,
}

/// Whether the failure is this app's own, and not the network, the sign-in or a host it does not support.
fn is_connect_install_defect(error: &HostError) -> bool {
    let is_logic = is_runtime_defect(&CaughtError {
        name: Some(error.name().to_owned()),
        ..CaughtError::default()
    });
    let named = [
        HOST_PROGRAM_MISSING_ERROR_NAME,
        HOST_PROGRAM_MISMATCH_ERROR_NAME,
    ];
    if is_logic || named.contains(&error.name()) {
        return true;
    }
    let Some(install) = error
        .install
        .filter(|_| error.name() == HostInstallError::NAME)
    else {
        return false;
    };
    install.code == HostInstallErrorCode::Checksum
        || install.step == HostInstallStep::Asset
        || install.step == HostInstallStep::Install && is_script_exit_code(install.exit_code)
}

const fn shown_state(state: RemoteLinkState) -> SshHostConnectionState {
    match state {
        RemoteLinkState::Connecting => SshHostConnectionState::Connecting,
        RemoteLinkState::Connected => SshHostConnectionState::Connected,
        RemoteLinkState::Reconnecting => SshHostConnectionState::Reconnecting,
        RemoteLinkState::Stopped => SshHostConnectionState::Stopped,
    }
}

pub(super) struct Connections {
    pub rows: Arc<dyn HostRows>,
    pub service: RemoteHostService,
    pub status: HostStatusBook,
    pub updater: Option<ProgramUpdater>,
    pub forwards: PortForwardPlan,
    pub probe: Arc<SpawnAgentProbe>,
    pub program: ReadHostProgram,
    pub program_may_arrive: bool,
    pub clock: Clock,
    pub events: Arc<dyn HostEvents>,
    pub reporter: Arc<dyn Reporter>,
    pub log: Log,
    /// The hosts that are being removed.
    pub removing: HeldHosts,
    pub first_connected: Mutex<HashSet<String>>,
    /// One for each host that said hello and may still refuse.
    pub hellos: Timers,
    /// One for each host whose network failed.
    pub retries: Timers,
}

impl Connections {
    fn log(&self, line: &str) {
        (self.log)(&format!("[remote] {line}"));
    }

    /// `remote-link`: what the link of a host reports of itself.
    pub fn note_link(
        self: &Arc<Self>,
        host_id: &str,
        state: RemoteLinkState,
        detail: Option<&str>,
    ) {
        let is_connected = state == RemoteLinkState::Connected;
        self.status.note_link(host_id, shown_state(state), detail);
        self.service.note_link_state(host_id, state);
        if is_connected {
            self.events.agents_may_differ(host_id);
            self.probe.forget_host(host_id);
            let (connections, id) = (self.clone(), host_id.to_owned());
            start(
                &async move { connections.read_program_version(&id).await }
                    .boxed()
                    .shared(),
            );
        } else {
            self.service.forget_program(host_id);
        }
        if let Some(updater) = &self.updater {
            updater.on_link_state(host_id, state);
        }
        if !is_connected {
            self.hellos.cancel(host_id);
        } else if !self.hellos.is_armed(host_id) {
            // A host that another installation holds says hello, and refuses right after. Then nothing follows.
            let (connections, id) = (Arc::downgrade(self), host_id.to_owned());
            self.hellos.arm(host_id, REFUSAL_AFTER_HELLO, move || {
                if let Some(connections) = connections.upgrade() {
                    connections.take_up(&id);
                }
            });
        }
    }

    /// Which program answers decides what it may be asked.
    async fn read_program_version(&self, host_id: &str) {
        if let Err(error) = self.service.program_info(host_id).await {
            self.log(&format!(
                "could not read the program version of {}: {error}",
                short_id(host_id)
            ));
        }
    }

    /// The host's link stayed up.
    fn take_up(self: &Arc<Self>, host_id: &str) {
        // Not marked, so that a removal that fails leaves the first connection to come.
        if self.removing.contains(host_id) {
            return;
        }
        if !lock(&self.first_connected).insert(host_id.to_owned()) {
            start(&self.events.reconnected(host_id).shared());
            return;
        }
        let recovered = self.events.first_connected(host_id);
        let (connections, id) = (self.clone(), host_id.to_owned());
        start(
            &async move { connections.prune_programs(&id).await }
                .boxed()
                .shared(),
        );
        let (connections, id) = (self.clone(), host_id.to_owned());
        let looked = async move {
            recovered.await;
            // Not before: an agent that was not taken back yet looks like a terminal nobody holds.
            connections.consider_program_update(&id);
        };
        start(&looked.boxed().shared());
    }

    /// Removes the versions of the program that nobody used for long, but not this app's.
    async fn prune_programs(&self, host_id: &str) {
        let Some(version) = app_version(&self.program) else {
            return;
        };
        let pruned = self
            .service
            .prune_versions(host_id, vec![version], PRUNE_AFTER_DAYS);
        if let Err(error) = pruned.await {
            self.log(&format!(
                "could not tidy old program versions on {}: {error}",
                short_id(host_id)
            ));
        }
    }

    pub fn consider_program_update(&self, host_id: &str) {
        if let Some(updater) = &self.updater {
            drop(updater.consider(host_id));
        }
    }

    /// The next connection counts as the first one again.
    pub fn expect_first_connect(&self, host_id: &str) {
        lock(&self.first_connected).remove(host_id);
        self.hellos.cancel(host_id);
    }

    pub fn hold_starts(&self, host_id: &str) -> Release {
        let release = self.removing.hold(host_id);
        self.hellos.cancel(host_id);
        if let Some(updater) = &self.updater {
            updater.forget_host(host_id);
        }
        release
    }

    /// One try, for a person who asked for it.
    pub fn connect_host(self: &Arc<Self>, host_id: &str) -> SharedAnswer<()> {
        self.retries.cancel(host_id);
        self.attempt(host_id, Try::default())
    }

    pub async fn connect_all(self: &Arc<Self>) -> Result<()> {
        let hosts = self.rows.list()?;
        let attempts = hosts.iter().map(|host| self.connect_and_retry(&host.id));
        join_all(attempts.collect::<Vec<_>>()).await;
        self.forwards.resend();
        Ok(())
    }

    /// `pty-host-restarted`: the process that held every link is a new one. What ran on the hosts still runs.
    ///
    /// Kept bug: a host that cannot be reached now is not tried again, because it still counts as connected.
    pub fn links_were_lost(self: &Arc<Self>) {
        for host_id in self.service.connected_hosts() {
            drop(self.connect_and_retry(&host_id));
        }
        self.forwards.resend();
    }

    fn connect_and_retry(self: &Arc<Self>, host_id: &str) -> SharedAnswer<()> {
        self.retries.cancel(host_id);
        let first = Try {
            retries: true,
            ..Try::default()
        };
        self.attempt(host_id, first)
    }

    fn attempt(self: &Arc<Self>, host_id: &str, this: Try) -> SharedAnswer<()> {
        // A later try leaves the row as it is, which already says what is wrong.
        if this.number == 0 {
            self.status
                .set(host_id, SshHostConnectionState::Connecting, None);
        }
        let connecting = self.service.connect(host_id);
        let (connections, host_id) = (self.clone(), host_id.to_owned());
        share(async move {
            match connecting.await {
                Ok(()) => connections.note_connected(&host_id),
                Err(error) => connections.note_failure(&host_id, &error, this),
            }
        })
    }

    fn note_connected(&self, host_id: &str) {
        self.retries.cancel(host_id);
        self.forwards.resend_host(host_id);
        // A link that was up already reports nothing new.
        if self.service.link_state(host_id) == Some(RemoteLinkState::Connected) {
            self.status
                .set(host_id, SshHostConnectionState::Connected, None);
        }
    }

    fn note_failure(self: &Arc<Self>, host_id: &str, error: &HostError, this: Try) {
        let message = error.message();
        let is_program_missing = error.name() == HOST_PROGRAM_MISSING_ERROR_NAME;
        let now = (self.clock)();
        let program_missing_since =
            is_program_missing.then(|| this.program_missing_since.unwrap_or(now));
        let may_arrive = self.program_may_arrive
            && program_missing_since.is_some_and(|since| {
                u128::from(now.saturating_sub(since)) < PROGRAM_MISSING_RETRY.as_millis()
            });
        let exit_code = error.install.and_then(|install| install.exit_code);
        let retries =
            this.retries && (may_arrive || is_transient_connect_failure(message, exit_code));
        // A program that is missing right after an update is there seconds later. So only the last look is told.
        if is_connect_install_defect(error) && !(is_program_missing && retries) {
            self.reporter
                .report(ReportSource::Host, error, CONNECT_INSTALL_STAGE, None);
        }
        self.log(&format!(
            "host {} was not connected: {message}",
            short_id(host_id)
        ));
        self.status
            .set(host_id, SshHostConnectionState::Unreachable, Some(message));
        if !retries {
            self.retries.cancel(host_id);
            return;
        }
        let next = Try {
            number: this.number + 1,
            program_missing_since,
            ..this
        };
        let (connections, id) = (Arc::downgrade(self), host_id.to_owned());
        self.retries
            .arm(host_id, connect_retry_delay(this.number), move || {
                if let Some(connections) = connections.upgrade()
                    && connections.is_retry_due(&id)
                {
                    drop(connections.attempt(&id, next));
                }
            });
    }

    /// Whether the host is still set up, stays, and is not up yet. Rows that cannot be read are an uncaught
    /// error in the original, which ends the retries too.
    fn is_retry_due(&self, host_id: &str) -> bool {
        let is_set_up = self.rows.get_by_id(host_id).map(|row| {
            row.is_some_and(|row| row.removed_at.as_deref().unwrap_or_default().is_empty())
        });
        match is_set_up {
            Ok(is_set_up) => {
                is_set_up && !self.removing.contains(host_id) && !self.service.is_connected(host_id)
            }
            Err(error) => {
                self.log(&format!(
                    "host {} is not tried again, because its row could not be read: {error}",
                    short_id(host_id)
                ));
                self.reporter
                    .report(ReportSource::Host, &error, "connect_retry", None);
                false
            }
        }
    }
}
