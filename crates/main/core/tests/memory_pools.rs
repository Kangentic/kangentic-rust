//! A program of its own, because the limit holds for the whole process and has to come before its threads.
#![cfg(all(target_os = "linux", target_env = "gnu"))]
#![expect(clippy::unwrap_used, reason = "a test stops where it goes wrong")]

#[path = "../src/diagnostics/memory_pools.rs"]
mod memory_pools;

use std::sync::{Arc, Barrier};
use std::thread;

/// The room the allocator takes for a pool, which begins at a multiple of its size.
const POOL: usize = 64 * 1024 * 1024;

/// A pool is a part that can be written, and behind it the rest of its room, which cannot be.
fn pools() -> usize {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    let regions: Vec<(usize, usize, bool)> = maps
        .lines()
        .map(|line| {
            let mut words = line.split_whitespace();
            let (from, to) = words.next().unwrap().split_once('-').unwrap();
            let address = |text| usize::from_str_radix(text, 16).unwrap();
            let can_be_written = words.next().unwrap().starts_with("rw");
            (address(from), address(to), can_be_written)
        })
        .collect();
    let is_pool = |pair: &&[(usize, usize, bool)]| {
        let [(from, end, true), (rest, to, false)] = pair[..] else {
            return false;
        };
        from % POOL == 0 && end == rest && to == from + POOL
    };
    regions.windows(2).filter(is_pool).count()
}

#[test]
fn forty_threads_share_a_few_pools() {
    const THREADS: usize = 40;
    assert!(
        memory_pools::share_memory_pools(),
        "the allocator took no limit"
    );
    let all_have_memory = Arc::new(Barrier::new(THREADS + 1));
    let counted = Arc::new(Barrier::new(THREADS + 1));
    let threads: Vec<_> = (0..THREADS)
        .map(|_| {
            let (all_have_memory, counted) = (Arc::clone(&all_have_memory), Arc::clone(&counted));
            thread::spawn(move || {
                let memory = vec![1_u8; 10_000];
                all_have_memory.wait();
                counted.wait();
                memory.len()
            })
        })
        .collect();
    all_have_memory.wait();
    let pools = pools();
    counted.wait();
    for thread in threads {
        assert_eq!(thread.join().unwrap(), 10_000);
    }
    // The first pool of a program is not among these, because it lies elsewhere.
    assert!((1..=4).contains(&pools), "{pools} pools");
}
