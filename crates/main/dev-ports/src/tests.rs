//! The cases of `dev-port-allocator.test.ts`, over the real ledger and real sockets. A made-up probe could only
//! agree with what the test had decided.

use std::collections::HashSet;
use std::error::Error;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener};
use std::time::Duration;

use kangentic_database::{SystemStamps, global_in_memory};
use kangentic_db_repositories::{DevPortListeners, DevPortRepository, FailureLog, SoftAccess};
use kangentic_shared_types::Number;
use rusqlite::Connection;

use super::*;

const FIRST: u16 = DEFAULT_DEV_PORT_RANGE_START;

/// A port nothing answers on, whatever this computer runs.
struct AllFree;

impl PortProbe for AllFree {
    fn is_free(&self, _port: u16) -> BoxFuture<'_, bool> {
        Box::pin(async { true })
    }
}

struct NoFailures;

impl FailureLog for NoFailures {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        panic!("{stage}: {error}");
    }

    fn degraded(&self, error: &(dyn Error + 'static), access: SoftAccess) {
        panic!("{}: {error}", access.operation);
    }
}

struct Ledger {
    connection: Connection,
    listeners: DevPortListeners,
}

impl Ledger {
    fn new() -> Self {
        Self {
            connection: global_in_memory(&SystemStamps).unwrap(),
            listeners: DevPortListeners::default(),
        }
    }

    fn open(&self) -> DevPortRepository<'_> {
        DevPortRepository::new(
            &self.connection,
            &SystemStamps,
            &self.listeners,
            &NoFailures,
        )
    }

    async fn reserve(&self, project_id: &str, task_id: &str, count: usize) -> Vec<u16> {
        self.reserve_in(project_id, task_id, count, DevPortRange::default())
            .await
    }

    async fn reserve_in(
        &self,
        project_id: &str,
        task_id: &str,
        count: usize,
        range: DevPortRange,
    ) -> Vec<u16> {
        let request = DevPortRequest {
            project_id,
            task_id,
            count,
            range,
            taken_on_host: None,
        };
        reserve_dev_ports(&self.open(), &AllFree, request)
            .await
            .unwrap()
    }
}

fn range(start: u16, end: u16) -> DevPortRange {
    DevPortRange {
        start: Some(Number::new(start.into())),
        end: Some(Number::new(end.into())),
    }
}

fn listen(address: impl Into<IpAddr>) -> std::io::Result<(TcpListener, u16)> {
    let listener = TcpListener::bind((address.into(), 0))?;
    let port = listener.local_addr()?.port();
    Ok((listener, port))
}

/// Both loopback addresses. A computer with no IPv6 has only the first.
fn loopback_listeners() -> Vec<(TcpListener, u16)> {
    let mut all = vec![listen(Ipv4Addr::LOCALHOST).unwrap()];
    all.extend(listen(Ipv6Addr::LOCALHOST));
    all
}

async fn assert_used_until_it_stops(listeners: Vec<(TcpListener, u16)>) {
    for (listener, port) in listeners {
        let address = listener.local_addr().unwrap();
        assert!(!LoopbackProbe.is_free(port).await, "{address} is listening");
        drop(listener);
        // A program that another test starts has a copy of the listener until it runs its own code.
        let is_free_soon = tokio::time::timeout(Duration::from_secs(10), async {
            while !LoopbackProbe.is_free(port).await {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        assert!(is_free_soon.await.is_ok(), "{address} has stopped");
    }
}

#[tokio::test]
async fn a_port_is_used_on_either_loopback_address_and_free_once_its_server_stops() {
    assert_used_until_it_stops(loopback_listeners()).await;
}

#[tokio::test]
#[ignore = "needs the VM: Windows opens a firewall prompt for a program that listens on every address"]
async fn a_port_is_used_by_a_server_that_listens_on_every_address() {
    let mut all = vec![listen(Ipv4Addr::UNSPECIFIED).unwrap()];
    all.extend(listen(Ipv6Addr::UNSPECIFIED));
    assert_used_until_it_stops(all).await;
}

#[tokio::test]
async fn a_port_another_program_holds_is_never_handed_out() {
    let ledger = Ledger::new();
    for (_listener, port) in loopback_listeners() {
        let request = DevPortRequest {
            project_id: "proj-1",
            task_id: "task-1",
            count: 1,
            range: range(port, port),
            taken_on_host: None,
        };
        let ports = reserve_dev_ports(&ledger.open(), &LoopbackProbe, request).await;
        assert_eq!(ports, Ok(vec![]));
    }
}

#[tokio::test]
async fn nothing_is_reserved_until_asked_and_then_from_the_start_of_the_range() {
    let ledger = Ledger::new();
    assert_eq!(get_dev_ports_for_task(&ledger.open(), "task-1"), [0_u16; 0]);
    assert_eq!(get_dev_port_for_task(&ledger.open(), "task-1"), None);
    assert_eq!(ledger.open().list_all(), []);

    let ports = ledger.reserve("proj-1", "task-1", 3).await;
    assert_eq!(ports, [FIRST, FIRST + 1, FIRST + 2]);
    assert_eq!(get_dev_ports_for_task(&ledger.open(), "task-1"), ports);
    assert_eq!(get_dev_port_for_task(&ledger.open(), "task-1"), Some(FIRST));
}

#[tokio::test]
async fn a_task_keeps_what_it_holds_and_only_more_is_added() {
    let ledger = Ledger::new();
    assert_eq!(ledger.reserve("proj-1", "task-1", 1).await, [FIRST]);
    assert_eq!(ledger.reserve("proj-1", "task-1", 1).await, [FIRST]);
    let topped = ledger.reserve("proj-1", "task-1", 3).await;
    assert_eq!(topped, [FIRST, FIRST + 1, FIRST + 2]);
    // Asking for fewer gives none back.
    assert_eq!(ledger.reserve("proj-1", "task-1", 1).await, [FIRST]);
    assert_eq!(get_dev_ports_for_task(&ledger.open(), "task-1"), topped);
}

#[tokio::test]
async fn two_tasks_never_share_a_port_and_a_release_frees_them_all() {
    let ledger = Ledger::new();
    assert_eq!(
        ledger.reserve("proj-1", "task-a", 2).await,
        [FIRST, FIRST + 1]
    );
    assert_eq!(
        ledger.reserve("proj-2", "task-b", 2).await,
        [FIRST + 2, FIRST + 3]
    );
    release_dev_port_for_task(&ledger.open(), "task-a");
    assert_eq!(
        ledger.reserve("proj-1", "task-c", 2).await,
        [FIRST, FIRST + 1]
    );
}

#[tokio::test]
async fn a_port_in_use_on_the_projects_host_is_left_out() {
    let ledger = Ledger::new();
    let taken = HashSet::from([FIRST]);
    let request = DevPortRequest {
        project_id: "proj-1",
        task_id: "task-1",
        count: 1,
        range: DevPortRange::default(),
        taken_on_host: Some(&taken),
    };
    let ports = reserve_dev_ports(&ledger.open(), &AllFree, request).await;
    assert_eq!(ports, Ok(vec![FIRST + 1]));
}

/// A ledger that was asked about this port just before another task took it.
struct TakenSince<'a>(DevPortRepository<'a>, u16);

impl DevPortLedger for TakenSince<'_> {
    fn list_for_task(&self, task_id: &str) -> Vec<DevPortLease> {
        DevPortLedger::list_for_task(&self.0, task_id)
    }

    fn get_by_port(&self, port: u16) -> Option<DevPortLease> {
        DevPortLedger::get_by_port(&self.0, port).filter(|_| port != self.1)
    }

    fn claim(&self, port: u16, project_id: &str, task_id: &str) -> bool {
        DevPortLedger::claim(&self.0, port, project_id, task_id)
    }

    fn release_by_task_id(&self, task_id: &str) {
        DevPortLedger::release_by_task_id(&self.0, task_id);
    }
}

#[tokio::test]
async fn a_port_another_task_took_while_it_was_looked_at_is_left_to_it() {
    let ledger = Ledger::new();
    let request = DevPortRequest {
        project_id: "proj-1",
        task_id: "task-1",
        count: 2,
        range: DevPortRange::default(),
        taken_on_host: None,
    };
    assert_eq!(ledger.reserve("proj-2", "task-2", 1).await, [FIRST]);
    let ports = reserve_dev_ports(&TakenSince(ledger.open(), FIRST), &AllFree, request).await;
    assert_eq!(ports, Ok(vec![FIRST + 1, FIRST + 2]));
    assert_eq!(get_dev_ports_for_task(&ledger.open(), "task-2"), [FIRST]);
}

#[tokio::test]
async fn a_range_that_runs_out_gives_a_short_list_and_its_holder_keeps_it() {
    let ledger = Ledger::new();
    let two = range(4500, 4501);
    assert_eq!(
        ledger.reserve_in("proj-1", "task-1", 3, two).await,
        [4500, 4501]
    );
    assert_eq!(
        ledger.reserve_in("proj-1", "task-2", 1, two).await,
        [0_u16; 0]
    );
    assert_eq!(
        get_dev_ports_for_task(&ledger.open(), "task-1"),
        [4500, 4501]
    );
}

#[tokio::test]
async fn a_count_of_none_is_one_and_a_range_that_makes_no_sense_is_the_default() {
    let ledger = Ledger::new();
    assert_eq!(ledger.reserve("proj-1", "none", 0).await, [FIRST]);
    let reversed = range(5000, 4000);
    assert_eq!(
        ledger.reserve_in("proj-1", "reversed", 1, reversed).await,
        [FIRST + 1]
    );
    let broken = DevPortRange {
        start: Some(Number::new(4500.5)),
        end: None,
    };
    assert_eq!(
        ledger.reserve_in("proj-1", "broken", 1, broken).await,
        [FIRST + 2]
    );
}

/// What Node says for the same number: `net.createConnection({ port: 65536 })`.
#[tokio::test]
async fn a_range_past_the_last_port_fails_as_node_does() {
    let ledger = Ledger::new();
    let request = DevPortRequest {
        project_id: "proj-1",
        task_id: "task-1",
        count: 2,
        range: DevPortRange {
            start: Some(Number::new(65535.0)),
            end: Some(Number::new(65536.0)),
        },
        taken_on_host: None,
    };
    let failure = reserve_dev_ports(&ledger.open(), &AllFree, request)
        .await
        .unwrap_err();
    assert_eq!(
        failure.to_string(),
        "Port should be >= 0 and < 65536. Received type number (65536)."
    );
    // The one before it was taken by then, and stays taken.
    assert_eq!(get_dev_ports_for_task(&ledger.open(), "task-1"), [65535]);
}

#[test]
fn the_default_range_misses_every_common_framework_port() {
    let default = DEFAULT_DEV_PORT_RANGE_START..=DEFAULT_DEV_PORT_RANGE_END;
    for port in [3000, 4200, 4321, 5000, 5173, 5174, 8000, 8080, 9000, 9229] {
        assert!(!default.contains(&port), "{port}");
    }
}

#[tokio::test]
async fn a_status_tells_whose_a_port_is_and_whether_it_is_used() {
    let ledger = Ledger::new();
    let (_outside, used) = listen(Ipv4Addr::LOCALHOST).unwrap();
    let (stopped, down) = listen(Ipv4Addr::LOCALHOST).unwrap();
    let (stopped_too, theirs) = listen(Ipv4Addr::LOCALHOST).unwrap();
    drop((stopped, stopped_too));
    ledger
        .reserve_in("proj-1", "task-1", 1, range(down, down))
        .await;
    ledger
        .reserve_in("proj-1", "task-2", 1, range(theirs, theirs))
        .await;

    let statuses = describe_dev_ports(
        &ledger.open(),
        &LoopbackProbe,
        "task-1",
        &[used, theirs, down],
    )
    .await;
    let status = |port, reservation, listening| DevPortStatus {
        port,
        reservation,
        listening,
    };
    assert_eq!(
        statuses,
        [
            status(used, None, true),
            status(theirs, Some(DevPortReservation::OtherTask), false),
            status(down, Some(DevPortReservation::ThisTask), false),
        ]
    );
    // Looking reserves nothing.
    assert_eq!(ledger.open().list_all().len(), 2);
}
