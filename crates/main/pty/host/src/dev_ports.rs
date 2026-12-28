//! Which ports a task's dev servers may use (`dev-port-allocator.ts`).
//!
//! The project decides its own ports. This only answers "give me N ports nothing else is using", so that two
//! agents that start a server at the same moment do not pick the same number. Nothing is reserved up front.
//!
//! A port has to clear two checks. The ledger says what was promised to a task, and a probe says what is free
//! right now, whoever holds it. A lease ends when its task or its project is deleted, and nothing sweeps one
//! before that.

mod probe;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use futures_util::future::BoxFuture;
use kangentic_db_repositories::DevPortRepository;
use kangentic_shared_types::{DevPortLease, Number};

pub use probe::LoopbackProbe;

/// The first port of the range used when none is set. It misses the default of every common framework, so the
/// first lease does not land on a server the user runs and has only stopped for now.
pub const DEFAULT_DEV_PORT_RANGE_START: u16 = 7300;
pub const DEFAULT_DEV_PORT_RANGE_END: u16 = 7499;

/// Who holds which port. The app's is [`DevPortRepository`].
pub trait DevPortLedger {
    /// The leases of a task, lowest port first.
    fn list_for_task(&self, task_id: &str) -> Vec<DevPortLease>;
    fn get_by_port(&self, port: u16) -> Option<DevPortLease>;
    /// Takes a port for a task. False when it was taken first.
    fn claim(&self, port: u16, project_id: &str, task_id: &str) -> bool;
    fn release_by_task_id(&self, task_id: &str);
}

impl DevPortLedger for DevPortRepository<'_> {
    fn list_for_task(&self, task_id: &str) -> Vec<DevPortLease> {
        Self::list_for_task(self, task_id)
    }

    fn get_by_port(&self, port: u16) -> Option<DevPortLease> {
        Self::get_by_port(self, Number::new(port.into()))
    }

    fn claim(&self, port: u16, project_id: &str, task_id: &str) -> bool {
        Self::claim(self, Number::new(port.into()), project_id, task_id)
    }

    fn release_by_task_id(&self, task_id: &str) {
        Self::release_by_task_id(self, task_id);
    }
}

/// Finds out whether a port of this computer is free.
pub trait PortProbe: Send + Sync {
    /// `isPortFree`: false too when no answer came in time.
    fn is_free(&self, port: u16) -> BoxFuture<'_, bool>;
}

/// Where to look for ports, as the settings have it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DevPortRange {
    pub start: Option<Number>,
    pub end: Option<Number>,
}

impl DevPortRange {
    /// The first and the last port. The default range stands in for one that is reversed or not whole.
    fn resolve(self) -> (f64, f64) {
        let start = self
            .start
            .map_or(f64::from(DEFAULT_DEV_PORT_RANGE_START), Number::get);
        let end = self
            .end
            .map_or(f64::from(DEFAULT_DEV_PORT_RANGE_END), Number::get);
        let whole = |port: f64| port.is_finite() && port.fract() == 0.0;
        if !whole(start) || !whole(end) || start > end {
            return (
                DEFAULT_DEV_PORT_RANGE_START.into(),
                DEFAULT_DEV_PORT_RANGE_END.into(),
            );
        }
        (start, end)
    }
}

/// The settings gave a range that leaves the ports there are. Node refused to connect to such a number, and
/// the whole request failed on it.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
#[error("Port should be >= 0 and < 65536. Received type number ({0}).")]
pub struct BadPort(pub Number);

impl BadPort {
    pub const CODE: &'static str = "ERR_SOCKET_BAD_PORT";
}

/// What a task asks for.
#[derive(Debug, Clone, Copy)]
pub struct DevPortRequest<'a> {
    pub project_id: &'a str,
    pub task_id: &'a str,
    /// How many the task is to have, with the ones it has. Less than one counts as one.
    pub count: usize,
    pub range: DevPortRange,
    /// The ports in use on the project's other computer, when it is on one.
    pub taken_on_host: Option<&'a HashSet<u16>>,
}

/// The lowest port a task holds, which is what `{{port}}` stands for.
#[must_use]
pub fn get_dev_port_for_task(ledger: &(impl DevPortLedger + ?Sized), task_id: &str) -> Option<u16> {
    get_dev_ports_for_task(ledger, task_id).into_iter().next()
}

/// The ports a task holds, lowest first.
#[must_use]
pub fn get_dev_ports_for_task(ledger: &(impl DevPortLedger + ?Sized), task_id: &str) -> Vec<u16> {
    let leases = ledger.list_for_task(task_id);
    leases
        .iter()
        .filter_map(|lease| as_port(lease.port))
        .collect()
}

/// Gives up every port of a task.
pub fn release_dev_port_for_task(ledger: &(impl DevPortLedger + ?Sized), task_id: &str) {
    ledger.release_by_task_id(task_id);
}

/// Reserves ports until the task holds as many as it asks for, and answers with them. The list is short when
/// the range runs out. Asking for fewer than it holds releases none.
///
/// # Errors
/// When the search reaches a number that is no port.
pub async fn reserve_dev_ports(
    ledger: &(impl DevPortLedger + ?Sized),
    probe: &(impl PortProbe + ?Sized),
    request: DevPortRequest<'_>,
) -> Result<Vec<u16>, BadPort> {
    let wanted = request.count.max(1);
    let mut reserved = get_dev_ports_for_task(ledger, request.task_id);
    if reserved.len() >= wanted {
        reserved.truncate(wanted);
        return Ok(reserved);
    }
    let (mut next, end) = request.range.resolve();
    while next <= end && reserved.len() < wanted {
        let port = as_port(Number::new(next)).ok_or(BadPort(Number::new(next)))?;
        next += 1.0;
        let taken_there = request
            .taken_on_host
            .is_some_and(|taken| taken.contains(&port));
        if ledger.get_by_port(port).is_some() || taken_there || !probe.is_free(port).await {
            continue;
        }
        if ledger.claim(port, request.project_id, request.task_id) {
            reserved.push(port);
        }
    }
    Ok(reserved)
}

/// Who a port is promised to, seen from one task. It never says which other task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevPortReservation {
    ThisTask,
    OtherTask,
}

impl DevPortReservation {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ThisTask => "this-task",
            Self::OtherTask => "other-task",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DevPortStatus {
    pub port: u16,
    pub reservation: Option<DevPortReservation>,
    /// Whether something uses it now, a program the ledger knows nothing of included.
    pub listening: bool,
}

/// What is known of some ports, in the order asked. The probe opens each one for a moment, so it looks at one
/// at a time.
pub async fn describe_dev_ports(
    ledger: &(impl DevPortLedger + ?Sized),
    probe: &(impl PortProbe + ?Sized),
    task_id: &str,
    ports: &[u16],
) -> Vec<DevPortStatus> {
    let mut statuses = Vec::with_capacity(ports.len());
    for &port in ports {
        let reservation = ledger.get_by_port(port).map(|lease| {
            if lease.task_id == task_id {
                DevPortReservation::ThisTask
            } else {
                DevPortReservation::OtherTask
            }
        });
        statuses.push(DevPortStatus {
            port,
            reservation,
            listening: !probe.is_free(port).await,
        });
    }
    statuses
}

fn as_port(number: Number) -> Option<u16> {
    number.as_i64().and_then(|port| u16::try_from(port).ok())
}
