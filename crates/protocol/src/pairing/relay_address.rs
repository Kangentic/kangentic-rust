//! Which relay addresses a phone's scanner accepts.
//!
//! The address arrives in a scanned QR code, so an attacker can choose it. The phone parses it with these
//! same rules, by hand, because its JavaScript engine reads URLs only in part. A URL library here would
//! answer differently on odd input, so this stays by hand too.

/// In UTF-8 bytes.
pub const MAX_RELAY_ADDRESS_LENGTH: usize = 512;

const LOOPBACK_WS_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

fn is_port(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// The authority without its `:port`, or `None` when a bracketed address is malformed.
///
/// After the closing bracket only a port may follow. Cutting there instead would read `[::1]evil.com` as
/// this computer.
fn host_without_port(authority: &str) -> Option<&str> {
    if authority.starts_with('[') {
        let (literal, rest) = authority.split_at(authority.find(']')? + 1);
        let only_a_port = rest.is_empty() || rest.strip_prefix(':').is_some_and(is_port);
        return only_a_port.then_some(literal);
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if is_port(port) => Some(host),
        // Not a port, so all of it is the host, which then fails the loopback check.
        _ => Some(authority),
    }
}

/// The host a `ws://` address dials, or `None` when it is not one or cannot be read.
fn plaintext_relay_host(relay_address: &str) -> Option<String> {
    let after_scheme = relay_address.strip_prefix("ws://")?;
    let authority = after_scheme.split(['/', '?', '#']).next()?;
    // Everything before an `@` is a user name, so `ws://127.0.0.1:8080@evil.test` dials evil.test.
    if authority.contains('@') {
        return None;
    }
    host_without_port(authority).map(str::to_lowercase)
}

/// Whether the phone's pairing scanner accepts this relay address: any `wss://`, and `ws://` only for
/// this computer.
///
/// A crafted QR code naming an unencrypted relay would route the whole ceremony through it, and the
/// pairing would then keep that relay for every later session.
#[must_use]
pub fn is_secure_relay_address(relay_address: &str) -> bool {
    relay_address.starts_with("wss://")
        || plaintext_relay_host(relay_address)
            .is_some_and(|host| LOOPBACK_WS_HOSTS.contains(&host.as_str()))
}
