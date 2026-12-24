//! The one answer to "is this address this computer?". The cookie rules and the navigation limit both use it.

/// `hostname` as a URL gives it, so an IPv6 address may stand in brackets.
#[must_use]
pub fn is_loopback_host(hostname: &str) -> bool {
    let host = hostname.to_lowercase();
    let host = without_brackets(&host);
    host == "localhost" || host.ends_with(".localhost") || host == "::1" || is_loopback_ipv4(host)
}

/// One `[` in front and one `]` behind, each on its own.
pub(crate) fn without_brackets(host: &str) -> &str {
    let host = host.strip_prefix('[').unwrap_or(host);
    host.strip_suffix(']').unwrap_or(host)
}

/// The four parts of `1.2.3.4`, each one to three digits. A part can be over 255.
pub(crate) fn ipv4_parts(host: &str) -> Option<[u16; 4]> {
    let mut parts = [0; 4];
    let mut texts = host.split('.');
    for part in &mut parts {
        let text = texts.next()?;
        if text.is_empty() || text.len() > 3 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *part = text.parse().ok()?;
    }
    texts.next().is_none().then_some(parts)
}

fn is_loopback_ipv4(host: &str) -> bool {
    host.starts_with("127.") && ipv4_parts(host).is_some()
}
