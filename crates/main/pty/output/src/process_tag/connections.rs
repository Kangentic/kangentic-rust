//! Pairs a listener with the clients on this computer that are connected to it.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv6Addr};

use indexmap::{IndexMap, IndexSet};

use super::scan::LocalConnection;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SocketState {
    Listen,
    Established,
    Other,
}

/// One TCP socket of this computer. An address and a port never leave the reader that made this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketRow {
    pub state: SocketState,
    pub local_address: IpAddr,
    pub local_port: u16,
    pub remote_address: IpAddr,
    pub remote_port: u16,
    pub owner_pids: Vec<u32>,
    /// Linux names a socket by this, and the owners are looked up afterwards.
    pub inode: Option<String>,
}

/// An accepted connection of one of the listeners asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenerConnection<'a> {
    /// The listener's end.
    pub server: &'a SocketRow,
    /// Who listens on the port, and who holds the accepted socket.
    pub listener_side: Vec<u32>,
    /// The client's end, when it is on this computer.
    pub peer: Option<&'a SocketRow>,
}

/// An IPv6 address, or the IPv4 one it stands for. One socket can be listed in either form.
#[must_use]
pub fn address_from_v6(bytes: [u8; 16]) -> IpAddr {
    let address = Ipv6Addr::from(bytes);
    address
        .to_ipv4_mapped()
        .map_or(IpAddr::V6(address), IpAddr::V4)
}

/// Which of `listener_pids` hold a listening socket, connected to or not.
#[must_use]
pub fn listening_pids_of(rows: &[SocketRow], listener_pids: &HashSet<u32>) -> Vec<u32> {
    let listening = rows.iter().filter(|row| row.state == SocketState::Listen);
    let pids: IndexSet<u32> = listening
        .flat_map(|row| &row.owner_pids)
        .filter(|pid| listener_pids.contains(pid))
        .copied()
        .collect();
    pids.into_iter().collect()
}

/// Every connection somebody made to one of `listener_pids`.
#[must_use]
pub fn connections_to_listeners<'a>(
    rows: &'a [SocketRow],
    listener_pids: &HashSet<u32>,
) -> Vec<ListenerConnection<'a>> {
    let mut listeners_by_port: IndexMap<u16, IndexSet<u32>> = IndexMap::new();
    for row in rows.iter().filter(|row| row.state == SocketState::Listen) {
        for pid in row
            .owner_pids
            .iter()
            .filter(|pid| listener_pids.contains(pid))
        {
            listeners_by_port
                .entry(row.local_port)
                .or_default()
                .insert(*pid);
        }
    }
    let established = || {
        rows.iter()
            .filter(|row| row.state == SocketState::Established)
    };
    let by_ends: HashMap<_, &SocketRow> = established()
        .map(|row| {
            (
                (
                    row.local_address,
                    row.local_port,
                    row.remote_address,
                    row.remote_port,
                ),
                row,
            )
        })
        .collect();
    established()
        .filter_map(|row| {
            let mut listener_side = listeners_by_port.get(&row.local_port)?.clone();
            let mut owners = row
                .owner_pids
                .iter()
                .filter(|pid| listener_pids.contains(pid))
                .peekable();
            owners.peek()?;
            listener_side.extend(owners);
            let other_end = (
                row.remote_address,
                row.remote_port,
                row.local_address,
                row.local_port,
            );
            Some(ListenerConnection {
                server: row,
                listener_side: listener_side.into_iter().collect(),
                peer: by_ends.get(&other_end).copied(),
            })
        })
        .collect()
}

/// The clients among `client_pids` that are connected to one of `listener_pids`.
#[must_use]
pub fn pair_local_connections(
    rows: &[SocketRow],
    listener_pids: &HashSet<u32>,
    client_pids: &HashSet<u32>,
) -> Vec<LocalConnection> {
    let mut pairs = IndexSet::new();
    for connection in connections_to_listeners(rows, listener_pids) {
        let clients = connection.peer.map_or(&[][..], |peer| &peer.owner_pids);
        for &client_pid in clients {
            if !client_pids.contains(&client_pid) || connection.listener_side.contains(&client_pid)
            {
                continue;
            }
            for &listener_pid in &connection.listener_side {
                pairs.insert(LocalConnection {
                    listener_pid,
                    client_pid,
                });
            }
        }
    }
    pairs.into_iter().collect()
}
