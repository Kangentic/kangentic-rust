//! Keeps the core small on Linux while agents work.
//!
//! The allocator of Linux gives nearly every thread a pool of its own, up to eight for each processor, and a pool
//! hardly ever gives memory back. The core's many small jobs go to its waiting threads in turn. So after one busy moment
//! some 70 pools filled up side by side, by 2.5 MB a minute in all, for hours.

/// Enough for the threads that work at the same moment. The rest of them wait.
const POOLS: i32 = 4;

/// Lets all threads share a few pools. Call it before the first thread starts: a pool that is there stays.
pub fn share_memory_pools() {
    // SAFETY: `mallopt` takes two numbers and keeps no pointer. It is called before another thread allocates.
    let is_taken = unsafe { libc::mallopt(libc::M_ARENA_MAX, POOLS) } == 1;
    if !is_taken {
        tracing::warn!("[CORE] the allocator took no limit for its memory pools");
    }
}
