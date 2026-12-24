//! `src/main/remote/connect-retry.ts`: whether a failed connection is tried again by itself, and when.

use std::time::Duration;

pub const CONNECT_RETRY_FIRST: Duration = Duration::from_secs(5);
pub const CONNECT_RETRY_CAP: Duration = Duration::from_secs(60);

/// The wait before the try after `attempt`, which counts from 0. It doubles up to the cap.
#[must_use]
pub fn connect_retry_delay(attempt: u32) -> Duration {
    2_u32
        .checked_pow(attempt)
        .map_or(CONNECT_RETRY_CAP, |times| {
            CONNECT_RETRY_FIRST.saturating_mul(times)
        })
        .min(CONNECT_RETRY_CAP)
}

/// What fails the same way again. One of these wins over a word of the network in the same message.
const PERMANENT_FAILURE: [&str; 8] = [
    "permission denied",
    "host key verification failed",
    "remote host identification has changed",
    "too many authentication failures",
    "the host address is not valid",
    "does not include the program to install",
    "checksum",
    "glibc",
];

const NETWORK_FAILURE: [&str; 14] = [
    "timed out",
    "connection refused",
    "connection reset",
    "connection closed",
    "could not resolve hostname",
    "name or service not known",
    "temporary failure in name resolution",
    "network is unreachable",
    "no route to host",
    "host is down",
    "kex_exchange_identification",
    "ssh_exchange_identification",
    "broken pipe",
    "connection timed out",
];

/// Whether the network failed, and not the sign-in or the install. A failure with no known words is not.
#[must_use]
pub fn is_transient_connect_failure(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    let says = |words: &&str| message.contains(words);
    !PERMANENT_FAILURE.iter().any(says) && NETWORK_FAILURE.iter().any(says)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn tells_the_network_from_the_rest() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "transient-connect-failure") {
            case.assert_returns(&is_transient_connect_failure(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn waits_longer_each_time() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "connect-retry-delay") {
            let delay = connect_retry_delay(case.argument(0));
            case.assert_returns(&u64::try_from(delay.as_millis()).unwrap_or(u64::MAX));
        }
    }
}
