//! How often to look for the first message of a conversation whose file is not there yet.

const FAST_POLL_SPAN_MS: i64 = 90_000;
const FAST_POLL_INTERVAL_MS: i64 = 1_000;
const SLOW_POLL_INTERVAL_MS: i64 = 5_000;

/// How long to wait before the next look, or `None` when there is no more time for one.
/// `capture_ceiling_ms` is how long after its start an agent's conversation is still looked for.
#[must_use]
pub fn next_first_message_scan_delay_ms(
    spawned_at_ms: i64,
    now_ms: i64,
    capture_ceiling_ms: i64,
) -> Option<i64> {
    let elapsed = now_ms - spawned_at_ms;
    let until_last_read = capture_ceiling_ms - 1_000 - elapsed;
    let interval = if elapsed < FAST_POLL_SPAN_MS {
        FAST_POLL_INTERVAL_MS
    } else {
        SLOW_POLL_INTERVAL_MS
    };
    (until_last_read > 0).then(|| interval.min(until_last_read))
}
