//! Reads the TCP table of a Windows computer.

use std::net::IpAddr;

use super::WindowsApi;
use crate::process_tag::connections::{SocketRow, SocketState, address_from_v6};
use crate::process_tag::readers::{bytes_at, port_at, u32_at};

const STATUS_DONE: u32 = 0;
const STATUS_BUFFER_TOO_SMALL: u32 = 122;
const STATE_LISTEN: u32 = 2;
const STATE_ESTABLISHED: u32 = 5;
const INITIAL_BYTES: u32 = 64 * 1024;
/// Added to the size Windows asked for, because connections come in between two calls.
const SPARE_BYTES: u32 = 4096;
const ATTEMPTS: usize = 4;

/// Which addresses a table holds. The numbers are Windows' own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AddressFamily {
    Ipv4 = 2,
    Ipv6 = 23,
}

/// Reads a `MIB_TCPTABLE_OWNER_PID` or a `MIB_TCP6TABLE_OWNER_PID`: a count, then the rows.
#[must_use]
pub fn parse_tcp_owner_pid_table(table: &[u8], family: AddressFamily) -> Vec<SocketRow> {
    let Some(count) = u32_at(table, 0) else {
        return Vec::new();
    };
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    let rows = &table[4..];
    match family {
        AddressFamily::Ipv4 => rows
            .chunks_exact(24)
            .take(count)
            .filter_map(parse_ipv4_row)
            .collect(),
        AddressFamily::Ipv6 => rows
            .chunks_exact(56)
            .take(count)
            .filter_map(parse_ipv6_row)
            .collect(),
    }
}

fn parse_ipv4_row(row: &[u8]) -> Option<SocketRow> {
    let address = |offset| bytes_at::<4>(row, offset).map(IpAddr::from);
    Some(SocketRow {
        state: state_of(u32_at(row, 0)?),
        local_address: address(4)?,
        local_port: port_at(row, 8)?,
        remote_address: address(12)?,
        remote_port: port_at(row, 16)?,
        owner_pids: vec![u32_at(row, 20)?],
        inode: None,
    })
}

fn parse_ipv6_row(row: &[u8]) -> Option<SocketRow> {
    let address = |offset| bytes_at(row, offset).map(address_from_v6);
    Some(SocketRow {
        state: state_of(u32_at(row, 48)?),
        local_address: address(0)?,
        local_port: port_at(row, 20)?,
        remote_address: address(24)?,
        remote_port: port_at(row, 44)?,
        owner_pids: vec![u32_at(row, 52)?],
        inode: None,
    })
}

const fn state_of(state: u32) -> SocketState {
    match state {
        STATE_LISTEN => SocketState::Listen,
        STATE_ESTABLISHED => SocketState::Established,
        _ => SocketState::Other,
    }
}

/// The sockets of both families.
pub(super) fn read_sockets(api: impl WindowsApi) -> Result<Vec<SocketRow>, String> {
    let mut rows = read_table(api, AddressFamily::Ipv4)?;
    rows.extend(read_table(api, AddressFamily::Ipv6)?);
    Ok(rows)
}

fn read_table(api: impl WindowsApi, family: AddressFamily) -> Result<Vec<SocketRow>, String> {
    let mut size = INITIAL_BYTES;
    for _ in 0..ATTEMPTS {
        size = size.saturating_add(SPARE_BYTES);
        let mut table = vec![0; usize::try_from(size).unwrap_or_default()];
        match api.tcp_table(family, &mut table, &mut size) {
            STATUS_DONE => return Ok(parse_tcp_owner_pid_table(&table, family)),
            STATUS_BUFFER_TOO_SMALL => {}
            status => return Err(format!("GetExtendedTcpTable failed with {status}")),
        }
    }
    Err("GetExtendedTcpTable outgrew its buffer".to_owned())
}
