//! A cache with two limits, and a wait with one.

use std::future::Future;
use std::hash::Hash;
use std::time::Duration;

use indexmap::IndexMap;

/// How much a cache keeps.
#[derive(Debug, Clone, Copy)]
pub struct BoundedLruOptions<SizeOf> {
    pub limit: usize,
    pub byte_budget: u64,
    pub size_of: SizeOf,
    /// The byte budget alone never goes below this many entries. `limit` does.
    pub min_retained: usize,
}

/// The size of everything in the map.
pub fn held_bytes<Key, Held>(map: &IndexMap<Key, Held>, size_of: impl Fn(&Held) -> u64) -> u64 {
    map.values().map(size_of).sum()
}

/// Puts an entry in as the newest one, then drops the oldest until both limits hold.
pub fn touch_bounded<Key: Hash + Eq, Held>(
    map: &mut IndexMap<Key, Held>,
    key: Key,
    value: Held,
    options: &BoundedLruOptions<impl Fn(&Held) -> u64>,
) {
    map.shift_remove(&key);
    map.insert(key, value);
    let mut retained = held_bytes(map, &options.size_of);
    // Each of the two limits holds only for a map that has an entry to drop.
    while (map.len() > options.limit
        || (retained > options.byte_budget && map.len() > options.min_retained))
        && let Some((_, evicted)) = map.shift_remove_index(0)
    {
        retained = retained.saturating_sub((options.size_of)(&evicted));
    }
}

/// Waits for the work, but no longer than `timeout`. `None` when the time ran out first.
///
/// The original leaves the work running after that. Here work that is handed over whole stops, so hand over
/// `&mut` a task's handle when it has to go on.
pub async fn bounded_wait<Work: Future>(work: Work, timeout: Duration) -> Option<Work::Output> {
    tokio::time::timeout(timeout, work).await.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn waits_no_longer_than_the_time() {
        assert_eq!(
            bounded_wait(async { 7 }, Duration::from_secs(1)).await,
            Some(7)
        );
        let mut slow = tokio::spawn(async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            7
        });
        assert!(
            bounded_wait(&mut slow, Duration::from_secs(1))
                .await
                .is_none()
        );
        assert_eq!(slow.await.ok(), Some(7));
    }
}
