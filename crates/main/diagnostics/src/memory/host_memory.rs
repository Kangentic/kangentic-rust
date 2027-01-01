//! How much memory the computer has left, once a minute.
//!
//! A crash report and the notice about a dead window carry the last reading, and a workflow holds its nudges
//! while it is low. Each system runs out of something else:
//!
//! - **Windows** of commit: what programs may reserve in all. An allocation fails there while RAM is free.
//! - **Linux** of RAM and swap together, as the kernel's `MemAvailable` counts RAM.
//! - **macOS** says itself how bad it is, as level 1, 2 or 4. Level 2 says too little, so there the kernel's
//!   percentage of free memory decides.
//!
//! A low spell starts under 2 GB or 5% of the limit, the smaller of the two, and ends above twice that. It
//! leaves one line in the log when it starts and one when it ends.

mod system;

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_shared_domain::js;
use kangentic_shared_types::{HostMemorySample, Number};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior};

pub use system::SystemHostMemory;

use crate::clock::{MeasuringClock, iso_string};
use crate::memory::process_metrics::AppProcesses;
use crate::{lock, sampling_tick};

const BYTES_PER_KB: Number = Number::new(1024.0);
const BYTES_PER_GB: f64 = 1024.0 * 1024.0 * 1024.0;
const ABSOLUTE_THRESHOLD_BYTES: f64 = 2.0 * BYTES_PER_GB;
const RELATIVE_THRESHOLD_FRACTION: f64 = 0.05;
const HYSTERESIS_MULTIPLIER: f64 = 2.0;
const SAMPLE_INTERVAL: Duration = Duration::from_secs(60);
/// What macOS said longer ago than two readings is not used.
const MAC_READING_MAX_AGE_MS: i64 = 2 * 60_000;

/// What the system counts, in KB: `process.getSystemMemoryInfo()`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MemoryCounters {
    pub total: Number,
    pub free: Number,
    /// Only on Linux.
    pub available: Option<Number>,
    /// Swap. On Windows this is the commit limit.
    pub swap_total: Option<Number>,
    /// On Windows what is left of the commit limit.
    pub swap_free: Option<Number>,
}

/// The computer's memory.
pub trait HostMemorySource: Send + Sync {
    fn platform(&self) -> Platform;
    fn counters(&self) -> io::Result<MemoryCounters>;
    /// macOS: `kern.memorystatus_vm_pressure_level`.
    fn pressure_level(&self) -> Option<i32>;
    /// macOS: `kern.memorystatus_level`, a percentage.
    fn free_percent(&self) -> Option<i32>;
}

/// `appCommitBytesOf(platform, appMetrics)`: what the app's own processes reserve. Only Windows says.
#[must_use]
pub fn app_commit_bytes(platform: Platform, processes: &dyn AppProcesses) -> Option<Number> {
    if !platform.is_windows() {
        return None;
    }
    let kilobytes = processes
        .list()
        .into_iter()
        .filter_map(|process| process.memory.private_bytes);
    let kilobytes = kilobytes.reduce(|sum, kilobytes| sum + kilobytes)?;
    Some(kilobytes * BYTES_PER_KB)
}

/// What macOS says of its memory. Both are `None` on the other systems.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MacPressure {
    pub level: Option<i32>,
    pub free_percent: Option<i32>,
}

/// The last answers of macOS: `createMacSysctlReader`. The original asks after each reading for the next one,
/// because there an answer takes a program. So a reading carries what macOS said a minute before.
#[derive(Default)]
struct MacReader {
    level: Option<(i32, i64)>,
    free_percent: Option<(i32, i64)>,
}

impl MacReader {
    fn current(&self, now_ms: i64) -> MacPressure {
        let fresh = |answer: Option<(i32, i64)>| {
            answer
                .filter(|(_, read_at)| now_ms - read_at <= MAC_READING_MAX_AGE_MS)
                .map(|(value, _)| value)
        };
        MacPressure {
            level: fresh(self.level),
            free_percent: fresh(self.free_percent),
        }
    }

    fn refresh(&mut self, source: &dyn HostMemorySource, now_ms: i64) {
        if source.platform() == Platform::MacOs {
            self.level = source.pressure_level().map(|level| (level, now_ms));
            self.free_percent = source.free_percent().map(|percent| (percent, now_ms));
        }
    }
}

/// `sampleHostMemory(options)`
pub fn sample_host_memory(
    source: &dyn HostMemorySource,
    pressure: MacPressure,
    now_ms: i64,
    processes: &dyn AppProcesses,
    live_session_count: Option<Number>,
) -> io::Result<HostMemorySample> {
    let platform = source.platform();
    let info = source.counters()?;
    let is_mac = platform == Platform::MacOs;
    let on = |wanted: Platform, kilobytes: Option<Number>| {
        kilobytes
            .filter(|_| platform == wanted)
            .map(|kilobytes| kilobytes * BYTES_PER_KB)
    };
    let level = pressure.level.filter(|_| is_mac);
    let percent = pressure.free_percent.filter(|_| is_mac);
    Ok(HostMemorySample {
        ts: iso_string(now_ms),
        platform: platform.to_string(),
        commit_limit_bytes: on(Platform::Windows, info.swap_total),
        commit_remaining_bytes: on(Platform::Windows, info.swap_free),
        physical_total_bytes: info.total * BYTES_PER_KB,
        physical_free_bytes: info.free * BYTES_PER_KB,
        physical_available_bytes: on(Platform::Linux, info.available),
        swap_total_bytes: Some(on(Platform::Linux, info.swap_total)),
        swap_free_bytes: Some(on(Platform::Linux, info.swap_free)),
        memory_pressure_level: Some(level.filter(|level| *level >= 0).map(Number::from)),
        memory_free_percent: Some(
            (percent.filter(|percent| (0..=100).contains(percent))).map(Number::from),
        ),
        app_commit_bytes: Some(app_commit_bytes(platform, processes)),
        live_session_count: Some(live_session_count),
    })
}

/// `pressureThreshold(commitLimitBytes)`: less than this left is low.
#[must_use]
pub fn pressure_threshold(limit_bytes: f64) -> f64 {
    ABSOLUTE_THRESHOLD_BYTES.min(limit_bytes * RELATIVE_THRESHOLD_FRACTION)
}

/// `recoveryLine(limitBytes)`: this much left ends a low spell.
#[must_use]
pub fn recovery_line(limit_bytes: f64) -> f64 {
    pressure_threshold(limit_bytes) * HYSTERESIS_MULTIPLIER
}

/// How much room the computer has, in the form its system can say.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MemoryHeadroom {
    Bytes {
        remaining: f64,
        limit: f64,
    },
    /// macOS's own verdict.
    Level {
        is_low: bool,
    },
}

fn platform_of(sample: &HostMemorySample) -> Option<Platform> {
    let mut platforms = Platform::ALL.iter().copied();
    platforms.find(|platform| platform.as_str() == sample.platform)
}

/// `memoryHeadroom(sample)`: `None` when the reading this system needs is missing.
#[must_use]
pub fn memory_headroom(sample: &HostMemorySample) -> Option<MemoryHeadroom> {
    let physical_total = sample.physical_total_bytes.get();
    match platform_of(sample)? {
        Platform::Windows => {
            let limit = sample.commit_limit_bytes?.get();
            let remaining = sample.commit_remaining_bytes?.get();
            (limit > 0.0).then_some(MemoryHeadroom::Bytes { remaining, limit })
        }
        Platform::Linux => {
            let available = sample.physical_available_bytes?.get();
            let swap = |bytes: Option<Option<Number>>| bytes.flatten().map_or(0.0, Number::get);
            (physical_total > 0.0).then(|| MemoryHeadroom::Bytes {
                remaining: available + swap(sample.swap_free_bytes),
                limit: physical_total + swap(sample.swap_total_bytes),
            })
        }
        Platform::MacOs => match sample.memory_pressure_level.flatten()?.as_i64()? {
            4 => Some(MemoryHeadroom::Level { is_low: true }),
            1 => Some(MemoryHeadroom::Level { is_low: false }),
            2 => {
                let free_percent = sample.memory_free_percent.flatten()?.get();
                (physical_total > 0.0).then_some(MemoryHeadroom::Bytes {
                    remaining: physical_total * (free_percent / 100.0),
                    limit: physical_total,
                })
            }
            _ => None,
        },
    }
}

/// Whether memory is low, held between the threshold and the recovery line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LowMemoryLatch {
    is_active: bool,
}

impl LowMemoryLatch {
    /// `updateLowMemoryLatch(headroom, latch)`: whether memory is low after this reading. A missing one
    /// changes nothing and answers no.
    pub fn update(&mut self, headroom: Option<MemoryHeadroom>) -> bool {
        match headroom {
            None => return false,
            Some(MemoryHeadroom::Level { is_low }) => self.is_active = is_low,
            Some(MemoryHeadroom::Bytes { remaining, limit }) => {
                if remaining < pressure_threshold(limit) {
                    self.is_active = true;
                } else if remaining >= recovery_line(limit) {
                    self.is_active = false;
                }
            }
        }
        self.is_active
    }
}

struct LowMemorySpell {
    started_at: i64,
    /// The three are missing until a reading in bytes comes.
    lowest_remaining: Option<f64>,
    first_limit: Option<f64>,
    last_limit: Option<f64>,
}

/// Follows low spells, for their two lines in the log.
#[derive(Default)]
pub struct LowMemorySpells {
    latch: LowMemoryLatch,
    spell: Option<LowMemorySpell>,
}

fn gigabytes(bytes: f64) -> String {
    format!("{} GB", js::to_fixed(bytes / BYTES_PER_GB, 1))
}

fn spell_start_line(headroom: MemoryHeadroom) -> String {
    match headroom {
        MemoryHeadroom::Level { .. } => {
            "Memory reads low: the system reports critical pressure.".to_owned()
        }
        MemoryHeadroom::Bytes { remaining, limit } => {
            format!(
                "Memory reads low: {} left of {}.",
                gigabytes(remaining),
                gigabytes(limit)
            )
        }
    }
}

fn spell_end_line(spell: &LowMemorySpell, now_ms: i64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a spell lasts far under 2^53 ms"
    )]
    let minutes = js::round((now_ms - spell.started_at) as f64 / 60_000.0).max(1.0);
    let line = format!("Memory recovered after {} min", Number::new(minutes));
    let (Some(lowest), Some(first), Some(last)) =
        (spell.lowest_remaining, spell.first_limit, spell.last_limit)
    else {
        return line + ".";
    };
    let limits = if first.to_bits() == last.to_bits() {
        gigabytes(last)
    } else {
        format!("{} then {}", gigabytes(first), gigabytes(last))
    };
    format!("{line}: lowest {} left, limit {limits}.", gigabytes(lowest))
}

impl LowMemorySpells {
    #[must_use]
    pub const fn is_in_spell(&self) -> bool {
        self.spell.is_some()
    }

    /// `trackLowMemorySpell(headroom, state, now)`: the line for the log when a spell starts or ends.
    pub fn track(&mut self, headroom: Option<MemoryHeadroom>, now_ms: i64) -> Option<String> {
        let headroom = headroom?;
        let is_low = self.latch.update(Some(headroom));
        let bytes = match headroom {
            MemoryHeadroom::Bytes { remaining, limit } => Some((remaining, limit)),
            MemoryHeadroom::Level { .. } => None,
        };
        let Some(spell) = &mut self.spell else {
            if !is_low {
                return None;
            }
            let limit = bytes.map(|(_, limit)| limit);
            self.spell = Some(LowMemorySpell {
                started_at: now_ms,
                lowest_remaining: bytes.map(|(remaining, _)| remaining),
                first_limit: limit,
                last_limit: limit,
            });
            return Some(spell_start_line(headroom));
        };
        if let Some((remaining, limit)) = bytes {
            let lowest = spell.lowest_remaining.unwrap_or(remaining);
            spell.lowest_remaining = Some(lowest.min(remaining));
            spell.first_limit.get_or_insert(limit);
            spell.last_limit = Some(limit);
        }
        if is_low {
            return None;
        }
        self.spell
            .take()
            .map(|spell| spell_end_line(&spell, now_ms))
    }
}

/// `simulateLowMemorySample(sample)`: the same reading with nothing left.
#[must_use]
pub fn simulate_low_memory_sample(sample: &HostMemorySample) -> HostMemorySample {
    let none_left = |bytes: Option<Number>| bytes.map(|_| Number::ZERO);
    let is_mac = platform_of(sample) == Some(Platform::MacOs);
    HostMemorySample {
        commit_remaining_bytes: none_left(sample.commit_limit_bytes),
        physical_available_bytes: none_left(sample.physical_available_bytes),
        swap_free_bytes: sample.swap_free_bytes.map(none_left),
        memory_pressure_level: if is_mac {
            Some(Some(Number::new(4.0)))
        } else {
            sample.memory_pressure_level
        },
        ..sample.clone()
    }
}

type OnSample = Box<dyn Fn(&HostMemorySample) + Send + Sync>;

/// What the sampler asks and tells the app.
pub struct HostMemoryOptions {
    pub processes: Arc<dyn AppProcesses>,
    /// How many agents run now.
    pub live_session_count: Box<dyn Fn() -> Option<Number> + Send + Sync>,
    /// A low spell started. Called once for each, after its line in the log and before `on_sample`.
    pub on_spell_start: OnSample,
    pub on_sample: OnSample,
}

/// The computer's memory, and its last reading.
pub struct HostMemory {
    source: Arc<dyn HostMemorySource>,
    clock: Arc<dyn MeasuringClock>,
    is_development: bool,
    is_simulated: AtomicBool,
    mac: Mutex<MacReader>,
    last: Mutex<Option<HostMemorySample>>,
}

impl HostMemory {
    /// `is_development` is `__KANGENTIC_DEV__`. Without it a low spell cannot be played.
    #[must_use]
    pub fn new(
        source: Arc<dyn HostMemorySource>,
        clock: Arc<dyn MeasuringClock>,
        is_development: bool,
    ) -> Self {
        Self {
            source,
            clock,
            is_development,
            is_simulated: AtomicBool::new(false),
            mac: Mutex::default(),
            last: Mutex::default(),
        }
    }

    /// `getLastHostMemorySample()`. It never reads anew, because a crash is no moment to ask for memory.
    #[must_use]
    pub fn last_sample(&self) -> Option<HostMemorySample> {
        lock(&self.last).clone()
    }

    /// `setSimulatedLowMemory(on)`: plays a low spell, for a look at what the app does then.
    pub fn set_simulated_low(&self, is_on: bool) {
        self.is_simulated.store(is_on, Ordering::Relaxed);
    }

    /// `sampleAsRead(sample)`: the reading everybody who judges it sees, with nothing left while a low spell
    /// is played.
    #[must_use]
    pub fn as_read(&self, sample: &HostMemorySample) -> HostMemorySample {
        if self.is_development && self.is_simulated.load(Ordering::Relaxed) {
            simulate_low_memory_sample(sample)
        } else {
            sample.clone()
        }
    }

    /// One reading.
    pub fn tick(&self, spells: &mut LowMemorySpells, options: &HostMemoryOptions) {
        sampling_tick("host-memory", || self.read(spells, options));
        self.ask_mac();
    }

    fn ask_mac(&self) {
        lock(&self.mac).refresh(&*self.source, self.clock.now_ms());
    }

    fn read(&self, spells: &mut LowMemorySpells, options: &HostMemoryOptions) {
        let now_ms = self.clock.now_ms();
        let count = (options.live_session_count)();
        let pressure = lock(&self.mac).current(now_ms);
        let sample =
            match sample_host_memory(&*self.source, pressure, now_ms, &*options.processes, count) {
                Ok(sample) => sample,
                Err(error) => {
                    tracing::error!("[host-memory] Sampling tick failed: {error}");
                    return;
                }
            };
        *lock(&self.last) = Some(sample.clone());
        let was_in_spell = spells.is_in_spell();
        if let Some(line) = spells.track(memory_headroom(&self.as_read(&sample)), now_ms) {
            // A warning, because those are always kept.
            tracing::warn!("[host-memory] {line}");
        }
        if !was_in_spell && spells.is_in_spell() {
            (options.on_spell_start)(&sample);
        }
        (options.on_sample)(&sample);
    }

    /// `startHostMemorySampler(options)`: reads once a minute until the answer is dropped, first after a
    /// minute. Call it inside a tokio runtime.
    #[must_use]
    pub fn start(self: &Arc<Self>, options: HostMemoryOptions) -> HostMemorySampler {
        self.ask_mac();
        let memory = Arc::clone(self);
        HostMemorySampler(tokio::spawn(async move {
            let mut spells = LowMemorySpells::default();
            let mut interval =
                tokio::time::interval_at(Instant::now() + SAMPLE_INTERVAL, SAMPLE_INTERVAL);
            interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                memory.tick(&mut spells, &options);
            }
        }))
    }
}

/// Reads until it is dropped.
pub struct HostMemorySampler(JoinHandle<()>);

impl Drop for HostMemorySampler {
    fn drop(&mut self) {
        self.0.abort();
    }
}
