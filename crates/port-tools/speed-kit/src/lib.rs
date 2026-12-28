//! The port's half of `scripts/port-speed.mjs`. The original's half is `scripts/port-speed/kit.ts`, and the two
//! measure in the same steps.
//!
//! A crate has one `examples/speed-<crate>.rs`, because two examples of one name would take each other's place:
//!
//! ```ignore
//! #[global_allocator]
//! static COUNTED: kangentic_speed_kit::Counted = kangentic_speed_kit::Counted;
//!
//! fn main() {
//!     let speed = kangentic_speed_kit::Speed::start();
//!     let text = speed.read("long.txt");
//!     speed.case("strip a long text", || strip(&text), |stripped| stripped.len().to_string());
//! }
//! ```
//!
//! Each case has the name it has in the original's file. Its answer has to be the original's as well, so that
//! both did the same work.

mod clock;

#[cfg(not(feature = "mimalloc"))]
use std::alloc::System as Allocator;
use std::alloc::{GlobalAlloc, Layout};
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[cfg(feature = "mimalloc")]
use mimalloc::MiMalloc as Allocator;

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);
static ALLOCATED: AtomicU64 = AtomicU64::new(0);

/// The system's allocator, or mimalloc with the feature of that name, with a count of what it is asked for.
pub struct Counted;

fn count(bytes: usize) {
    ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    ALLOCATED.fetch_add(bytes as u64, Ordering::Relaxed);
}

// SAFETY: every call goes to the allocator as it came. The counting allocates nothing.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: the caller keeps the promises of `alloc`.
        unsafe { Allocator.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: the caller keeps the promises of `alloc_zeroed`.
        unsafe { Allocator.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, place: *mut u8, layout: Layout) {
        // SAFETY: the caller keeps the promises of `dealloc`.
        unsafe { Allocator.dealloc(place, layout) }
    }

    unsafe fn realloc(&self, place: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        // SAFETY: the caller keeps the promises of `realloc`.
        unsafe { Allocator.realloc(place, layout, size) }
    }
}

/// How long a case runs before it counts, and how long it counts.
const WARM_UP: Duration = Duration::from_millis(100);
const SAMPLE: Duration = Duration::from_millis(200);
/// The most calls between two readings of the clock. A case that uses up its input holds that many of them at once.
const GROUP: usize = 5_000;
const GROUP_MADE: usize = 32;
/// How long a group should take, because reading the clock takes some microseconds.
const GROUP_NANOSECONDS: u128 = 300_000;

pub struct Speed {
    folder: PathBuf,
    only: Option<String>,
}

impl Speed {
    /// Reads what `port-speed.mjs` hands over: the folder with the input, and the cases to run.
    #[must_use]
    pub fn start() -> Self {
        let mut arguments = std::env::args().skip(1);
        let folder = arguments.next().unwrap_or_else(|| ".".to_owned());
        Self {
            folder: PathBuf::from(folder),
            only: arguments.next().filter(|name| !name.is_empty()),
        }
    }

    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// One of the input files, as text.
    #[must_use]
    #[expect(
        clippy::panic,
        reason = "a measuring program has nothing to go on with"
    )]
    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.folder.join(name))
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    fn runs(&self, name: &str) -> bool {
        self.only.as_deref().is_none_or(|only| name.contains(only))
    }

    /// Work that can be done again and again.
    pub fn case<T>(
        &self,
        name: &str,
        mut work: impl FnMut() -> T,
        answer: impl FnOnce(&T) -> String,
    ) {
        self.measure(name, GROUP, || (), |()| work(), answer);
    }

    /// Work that uses up what `make` gives it. Making it is not counted.
    pub fn case_from<I, T>(
        &self,
        name: &str,
        make: impl FnMut() -> I,
        work: impl FnMut(I) -> T,
        answer: impl FnOnce(&T) -> String,
    ) {
        self.measure(name, GROUP_MADE, make, work, answer);
    }

    fn measure<I, T>(
        &self,
        name: &str,
        most: usize,
        mut make: impl FnMut() -> I,
        mut work: impl FnMut(I) -> T,
        answer: impl FnOnce(&T) -> String,
    ) {
        if !self.runs(name) {
            return;
        }
        let made = make();
        let (counted, bytes) = (
            ALLOCATIONS.load(Ordering::Relaxed),
            ALLOCATED.load(Ordering::Relaxed),
        );
        let result = black_box(work(made));
        let counted = ALLOCATIONS.load(Ordering::Relaxed) - counted;
        let bytes = ALLOCATED.load(Ordering::Relaxed) - bytes;
        let answer = answer(&result);
        drop(result);

        // The first call is slow, so a later one says how many make a group.
        let made = make();
        let second = Instant::now();
        drop(black_box(work(made)));
        let group = usize::try_from(GROUP_NANOSECONDS / second.elapsed().as_nanos().max(1))
            .unwrap_or(1)
            .clamp(1, most);
        let mut results = Vec::with_capacity(group);
        let mut run = |long: Duration| {
            let (mut times, mut wall, mut processor) = (0_u32, Duration::ZERO, 0.0);
            let ends = Instant::now() + long * 4;
            while wall < long && Instant::now() < ends || times == 0 {
                let made: Vec<I> = (0..group).map(|_| make()).collect();
                let before = clock::processor_time();
                let started = Instant::now();
                for one in made {
                    results.push(black_box(work(black_box(one))));
                }
                // Throwing the results away counts, as collecting them does for the original.
                results.clear();
                wall += started.elapsed();
                processor += clock::processor_time() - before;
                times += u32::try_from(group).unwrap_or(u32::MAX);
            }
            (times, wall, processor)
        };
        run(WARM_UP);
        let (times, wall, processor) = run(SAMPLE);
        print(&serde_json::json!({
            "name": name,
            "times": times,
            "processor": processor / f64::from(times),
            "wall": wall.as_secs_f64() * 1e6 / f64::from(times),
            "allocations": counted,
            "bytes": bytes,
            "answer": answer,
        }));
    }

    /// Work an app does once, at its start. Nothing warms it up.
    pub fn once<T>(&self, name: &str, work: impl FnOnce() -> T, answer: impl FnOnce(&T) -> String) {
        if !self.runs(name) {
            return;
        }
        let (counted, bytes) = (
            ALLOCATIONS.load(Ordering::Relaxed),
            ALLOCATED.load(Ordering::Relaxed),
        );
        let before = clock::processor_time();
        let started = Instant::now();
        let result = black_box(work());
        let wall = started.elapsed();
        let processor = clock::processor_time() - before;
        print(&serde_json::json!({
            "name": name,
            "times": 1,
            "processor": processor,
            "wall": wall.as_secs_f64() * 1e6,
            "allocations": ALLOCATIONS.load(Ordering::Relaxed) - counted,
            "bytes": ALLOCATED.load(Ordering::Relaxed) - bytes,
            "answer": answer(&result),
        }));
    }
}

fn print(line: &serde_json::Value) {
    println!("@speed {line}");
}
