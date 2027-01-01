//! How many files, sockets and pipes the process holds open.
//!
//! A process that runs out of them fails everywhere at once, and nothing in such an error says why. So the
//! table is read every few minutes, and an error report carries what was read, in buckets and with no path.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_shared_types::{
    DescriptorKind, DescriptorReading, DescriptorReadingValue, DescriptorReadingValueFull, Number,
};

use crate::{lock, sampling_tick};

mod system;
pub use system::SystemDescriptors;

/// The process's own table, behind a trait.
pub trait Descriptors: Send + Sync {
    fn platform(&self) -> Platform;
    /// How long the process runs, in seconds.
    fn uptime_seconds(&self) -> f64;
    /// Opens the null device, closes it, and gives the number it had, which is the lowest one free.
    fn lowest_free(&self) -> TableReading;
    /// The names in `/proc/self/fd` or `/dev/fd`, or `None` when the folder cannot be read.
    fn listed(&self) -> Option<Vec<String>>;
    /// Linux: where the entry's link leads.
    fn link_target(&self, name: &str) -> Option<String>;
    /// macOS: what the entry is.
    fn stat_kind(&self, name: &str) -> Option<DescriptorKind>;
}

/// One look at the table. The order is the one the peak goes by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum TableReading {
    #[default]
    Unknown,
    /// The lowest number free, so at least this many are open.
    Free(u32),
    /// Nothing could be opened any more.
    Full,
}

impl From<TableReading> for DescriptorReading {
    fn from(reading: TableReading) -> Self {
        match reading {
            TableReading::Unknown => None,
            TableReading::Free(number) => Some(DescriptorReadingValue::Number(number.into())),
            TableReading::Full => Some(DescriptorReadingValue::Full(
                DescriptorReadingValueFull::Full,
            )),
        }
    }
}

/// How many of each kind are open, every kind named.
pub type DescriptorKindCounts = IndexMap<DescriptorKind, Number>;

/// The first reading at or above this is reported.
pub const DEFAULT_HIGH_MARK: u32 = 2048;
const DEFAULT_INTERVAL: Duration = Duration::from_secs(5 * 60);

fn bucket_count(count: f64) -> &'static str {
    match count {
        count if count < 64.0 => "<64",
        count if count < 256.0 => "64-255",
        count if count < 1024.0 => "256-1023",
        count if count < 2048.0 => "1024-2047",
        count if count < 4096.0 => "2048-4095",
        count if count < 8192.0 => "4096-8191",
        _ => "8192+",
    }
}

/// A reading as one of a few fixed words.
#[must_use]
pub fn bucket_descriptor_reading(reading: TableReading) -> &'static str {
    match reading {
        TableReading::Unknown => "unknown",
        TableReading::Full => "full",
        TableReading::Free(number) => bucket_count(f64::from(number)),
    }
}

/// How long the app runs, as one of a few fixed words.
#[must_use]
pub fn bucket_uptime(seconds: f64) -> &'static str {
    const HOUR: f64 = 3600.0;
    match seconds {
        seconds if seconds < 600.0 => "<10m",
        seconds if seconds < HOUR => "10m-1h",
        seconds if seconds < 4.0 * HOUR => "1-4h",
        seconds if seconds < 12.0 * HOUR => "4-12h",
        seconds if seconds < 24.0 * HOUR => "12-24h",
        seconds if seconds < 72.0 * HOUR => "1-3d",
        _ => "3d+",
    }
}

/// What a link in `/proc/self/fd` leads to.
#[must_use]
pub fn classify_descriptor_link(target: &str) -> DescriptorKind {
    match target {
        "anon_inode:[eventfd]" => DescriptorKind::Eventfd,
        "anon_inode:[eventpoll]" => DescriptorKind::Epoll,
        "anon_inode:inotify" => DescriptorKind::Inotify,
        _ if target.starts_with("socket:") => DescriptorKind::Socket,
        _ if target.starts_with("pipe:") => DescriptorKind::Pipe,
        _ if target.starts_with("anon_inode:") => DescriptorKind::AnonOther,
        _ if target.starts_with("/memfd:") || target.starts_with("/dev/shm/") => {
            DescriptorKind::MemfdShm
        }
        _ if target.starts_with("/dev/") => DescriptorKind::CharDevice,
        _ if target.starts_with('/') => DescriptorKind::File,
        _ => DescriptorKind::Other,
    }
}

/// How many of each kind are open now. `None` on Windows, whose table does not hold them, and when the list
/// itself cannot be opened. One that closes during the read is left out.
#[must_use]
pub fn read_descriptor_kinds(descriptors: &dyn Descriptors) -> Option<DescriptorKindCounts> {
    let on_linux = match descriptors.platform() {
        Platform::Windows => return None,
        platform => platform == Platform::Linux,
    };
    let mut counts: DescriptorKindCounts = DescriptorKind::ALL
        .iter()
        .map(|kind| (*kind, Number::ZERO))
        .collect();
    for name in descriptors.listed()? {
        let kind = if on_linux {
            descriptors
                .link_target(&name)
                .map(|target| classify_descriptor_link(&target))
        } else {
            descriptors.stat_kind(&name)
        };
        if let Some(count) = kind.and_then(|kind| counts.get_mut(&kind)) {
            *count += Number::new(1.0);
        }
    }
    Some(counts)
}

type Tags = IndexMap<String, String>;

fn kind_tags(counts: &DescriptorKindCounts) -> Tags {
    let tag = |(kind, count): (&DescriptorKind, &Number)| {
        (format!("kind_{kind}"), bucket_count(count.get()).to_owned())
    };
    counts.iter().map(tag).collect()
}

#[derive(Default)]
struct Probe {
    latest: TableReading,
    peak: TableReading,
    heard_high: bool,
}

type SharedProbe = Arc<Mutex<Probe>>;

struct KeptKinds {
    tags: Tags,
    uptime: &'static str,
}

/// What the app knows of its table: the last reading, the highest one, and the last breakdown by kind.
pub struct DescriptorTable {
    descriptors: Arc<dyn Descriptors>,
    pty_host_in_main: AtomicBool,
    /// `None` while nothing reads the table. A probe that was replaced goes on with its own readings.
    probe: Mutex<Option<SharedProbe>>,
    kept_kinds: Mutex<Option<KeptKinds>>,
}

impl DescriptorTable {
    #[must_use]
    pub fn new(descriptors: Arc<dyn Descriptors>) -> Self {
        Self {
            descriptors,
            pty_host_in_main: AtomicBool::new(false),
            probe: Mutex::default(),
            kept_kinds: Mutex::default(),
        }
    }

    /// The terminals run in the main process from now on, so their files count here too.
    pub fn mark_pty_host_running_in_main(&self) {
        self.pty_host_in_main.store(true, Ordering::Relaxed);
    }

    fn tags_for(&self, latest: TableReading, peak: TableReading) -> Tags {
        let in_main = self.pty_host_in_main.load(Ordering::Relaxed);
        let tags = [
            ("descriptor_latest", bucket_descriptor_reading(latest)),
            ("descriptor_peak", bucket_descriptor_reading(peak)),
            ("uptime", bucket_uptime(self.descriptors.uptime_seconds())),
            ("pty_host_in_main", if in_main { "true" } else { "false" }),
        ];
        tags.map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into()
    }

    /// The last reading and the highest of this run. `None` while nothing reads the table.
    #[must_use]
    pub fn reading(&self) -> Option<(TableReading, TableReading)> {
        let probe = lock(&self.probe).clone()?;
        let probe = lock(&probe);
        Some((probe.latest, probe.peak))
    }

    /// The lowest number free now.
    #[must_use]
    pub fn read_now(&self) -> TableReading {
        self.descriptors.lowest_free()
    }

    /// How many of each kind are open now.
    #[must_use]
    pub fn kinds_now(&self) -> Option<DescriptorKindCounts> {
        read_descriptor_kinds(&*self.descriptors)
    }

    /// The tags of an error report about the table.
    #[must_use]
    pub fn context(&self) -> Tags {
        let (latest, peak) = self.reading().unwrap_or_default();
        let mut tags = self.tags_for(latest, peak);
        let at_report = bucket_descriptor_reading(self.read_now());
        tags.insert("at_report".to_owned(), at_report.to_owned());
        tags
    }

    /// Reads the breakdown and keeps it, for the time the table is full and cannot list itself.
    pub fn refresh_kinds(&self) -> Option<DescriptorKindCounts> {
        let counts = self.kinds_now()?;
        *lock(&self.kept_kinds) = Some(KeptKinds {
            tags: kind_tags(&counts),
            uptime: bucket_uptime(self.descriptors.uptime_seconds()),
        });
        Some(counts)
    }

    /// The breakdown for an error report: read now, or the one kept, or all unknown. `None` on Windows.
    #[must_use]
    pub fn kinds_context(&self) -> Option<Tags> {
        if self.descriptors.platform() == Platform::Windows {
            return None;
        }
        let source = if self.refresh_kinds().is_some() {
            "fresh"
        } else {
            "cached"
        };
        let (mut tags, uptime, source) = match &*lock(&self.kept_kinds) {
            Some(kept) => (kept.tags.clone(), kept.uptime, source),
            None => {
                let unknown =
                    |kind: &DescriptorKind| (format!("kind_{kind}"), "unknown".to_owned());
                let uptime = bucket_uptime(self.descriptors.uptime_seconds());
                (
                    DescriptorKind::ALL.iter().map(unknown).collect(),
                    uptime,
                    "unavailable",
                )
            }
        };
        tags.insert("kinds_at".to_owned(), uptime.to_owned());
        tags.insert("source".to_owned(), source.to_owned());
        Some(tags)
    }

    /// Reads the table once. The first reading at the high mark or above goes to `on_high`.
    pub fn tick(&self, on_high: impl FnOnce(&Tags)) {
        let probe = Arc::clone(lock(&self.probe).get_or_insert_default());
        self.read_into(&probe, on_high);
    }

    fn read_into(&self, probe: &Mutex<Probe>, on_high: impl FnOnce(&Tags)) {
        let reading = self.descriptors.lowest_free();
        let is_high = reading >= TableReading::Free(DEFAULT_HIGH_MARK);
        let (is_first_high, latest, peak) = {
            let mut probe = lock(probe);
            probe.latest = reading;
            probe.peak = probe.peak.max(reading);
            let is_first = is_high && !probe.heard_high;
            probe.heard_high |= is_high;
            (is_first, probe.latest, probe.peak)
        };
        if is_high {
            self.refresh_kinds();
        }
        if is_first_high {
            on_high(&self.tags_for(latest, peak));
        }
    }

    /// Reads the table now and every five minutes, until the answer is dropped. `on_high` hears of the first
    /// high reading. Has to be called inside a tokio runtime.
    #[must_use = "the readings stop when this is dropped"]
    pub fn start(
        self: &Arc<Self>,
        on_high: impl Fn(&Tags) + Send + Sync + 'static,
    ) -> DescriptorTableProbe {
        let probe = SharedProbe::default();
        *lock(&self.probe) = Some(Arc::clone(&probe));
        let on_high = move |tags: &Tags| {
            tracing::warn!(
                "[descriptor-table] Main holds {} file descriptors after {} (pty host in main: {}).",
                tags["descriptor_latest"],
                tags["uptime"],
                tags["pty_host_in_main"]
            );
            on_high(tags);
        };
        let (table, readings) = (Arc::clone(self), Arc::clone(&probe));
        let tick = move || {
            sampling_tick("descriptor-table", || table.read_into(&readings, &on_high));
        };
        tick();
        let task = tokio::spawn(async move {
            let mut rounds = tokio::time::interval(DEFAULT_INTERVAL);
            rounds.tick().await;
            loop {
                rounds.tick().await;
                tick();
            }
        });
        DescriptorTableProbe {
            table: Arc::clone(self),
            probe,
            task,
        }
    }
}

/// The readings of [`DescriptorTable::start`]. They stop when it is dropped.
pub struct DescriptorTableProbe {
    table: Arc<DescriptorTable>,
    probe: SharedProbe,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for DescriptorTableProbe {
    fn drop(&mut self) {
        self.task.abort();
        lock(&self.table.probe).take_if(|live| Arc::ptr_eq(live, &self.probe));
    }
}
