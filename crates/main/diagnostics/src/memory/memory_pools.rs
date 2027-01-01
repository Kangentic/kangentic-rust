//! Keeps the core small on Linux while agents work.
//!
//! The allocator of Linux gives nearly every thread a pool of its own, up to eight for each processor, and a pool
//! hardly ever gives memory back. The core's many small jobs go to its waiting threads in turn. So after one busy moment
//! some 70 pools filled up side by side, by 2.5 MB a minute in all, for hours.

/// Enough for the threads that work at the same moment. The rest of them wait.
const POOLS: i32 = 4;

/// Lets all threads share a few pools, and says whether the allocator took that. Call it before the first thread starts:
/// a pool that is there stays.
#[must_use]
pub fn share_memory_pools() -> bool {
    // SAFETY: `mallopt` takes two numbers and keeps no pointer. It is called before another thread allocates.
    unsafe { libc::mallopt(libc::M_ARENA_MAX, POOLS) == 1 }
}
