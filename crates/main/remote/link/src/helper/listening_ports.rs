//! Which ports on the host something listens on, read from the kernel's tables.

use indexmap::IndexSet;

use super::host_files::HostFiles;
use crate::error::RemoteError;
use crate::host_path::join;

/// The kernel's number for a socket that listens.
const LISTEN_STATE: &str = "0A";

/// Whether `localhost` on the host reaches a listener bound to this address, written as the kernel does: hex,
/// each 32-bit word with its lowest byte first.
#[must_use]
pub fn is_reachable_through_localhost(address_hex: &str) -> bool {
    const ANY_V4: &str = "00000000";
    let hex = address_hex.to_ascii_uppercase();
    let is_loopback_v4 = |hex: &str| hex.get(6..8) == Some("7F");
    match hex.len() {
        8 => hex == ANY_V4 || is_loopback_v4(&hex),
        32 => {
            hex.bytes().all(|digit| digit == b'0')
                || hex == "00000000000000000000000001000000"
                || hex
                    .strip_prefix("0000000000000000FFFF0000")
                    .is_some_and(|v4| v4 == ANY_V4 || is_loopback_v4(v4))
        }
        _ => false,
    }
}

/// The ports in one of the kernel's tables, each once. A row that makes no sense is skipped.
#[must_use]
pub fn parse_listening_ports(table: &str) -> IndexSet<u16> {
    table
        .split('\n')
        .skip(1)
        .filter_map(listening_port)
        .collect()
}

fn listening_port(row: &str) -> Option<u16> {
    let columns: Vec<&str> = row.split_whitespace().collect();
    if *columns.get(3)? != LISTEN_STATE {
        return None;
    }
    let mut local = columns[1].split(':');
    let (address, port) = (local.next()?, local.next()?);
    if !is_reachable_through_localhost(address) {
        return None;
    }
    let digits = port
        .find(|digit: char| !digit.is_ascii_hexdigit())
        .unwrap_or(port.len());
    u16::from_str_radix(&port[..digits], 16)
        .ok()
        .filter(|port| *port > 0)
}

/// Every port, lowest first. A host with IPv6 off has no table for it.
///
/// # Errors
/// When a table cannot be read, rather than saying that nothing listens.
pub fn read_listening_ports(
    files: &dyn HostFiles,
    proc_folder: &str,
) -> Result<Vec<u16>, RemoteError> {
    let net = join(proc_folder, "net");
    let version_4 = files.read(&join(&net, "tcp"))?;
    let version_6 = match files.read(&join(&net, "tcp6")) {
        Err(error) if error.has_code("ENOENT") => Vec::new(),
        table => table?,
    };
    let mut ports = parse_listening_ports(&String::from_utf8_lossy(&version_4));
    ports.extend(parse_listening_ports(&String::from_utf8_lossy(&version_6)));
    ports.sort_unstable();
    Ok(ports.into_iter().collect())
}
