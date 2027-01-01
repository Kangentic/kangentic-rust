//! What each process of the app uses, for a bug report. Read when somebody asks, and kept nowhere.

use kangentic_agent_common::Platform;
use kangentic_shared_types::{
    DescriptorReading, Number, ProcessMetrics, ProcessMetricsMain,
    ProcessMetricsMainDescriptorTable, ProcessMetricsProcess, ProcessMetricsVersions,
};

use crate::clock::{MeasuringClock, iso_string};
use crate::memory::descriptor_table::DescriptorTable;

/// The processes of the app itself: `app.getAppMetrics()`. The window library knows which they are.
pub trait AppProcesses: Send + Sync {
    /// Sizes are in KB, as Electron gives them. `private_bytes` is there only on Windows.
    fn list(&self) -> Vec<ProcessMetricsProcess>;
}

/// Node's word for the processor this was built for.
#[must_use]
pub const fn node_arch() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "x64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        std::env::consts::ARCH
    }
}

/// `getProcessMetrics()`
///
/// The app has no JavaScript heap, so the four numbers about one are 0. What the main process holds in all is
/// its own entry in the list.
#[must_use]
pub fn get_process_metrics(
    processes: &dyn AppProcesses,
    descriptors: &DescriptorTable,
    clock: &dyn MeasuringClock,
    uptime_seconds: f64,
    versions: ProcessMetricsVersions,
) -> ProcessMetrics {
    let processes = processes.list();
    let own_pid = f64::from(std::process::id());
    let own = processes.iter().find(|process| process.pid == own_pid);
    let probed = descriptors.reading();
    let kinds = descriptors.kinds_now();
    ProcessMetrics {
        ts: iso_string(clock.now_ms()),
        uptime_sec: Number::new(uptime_seconds),
        platform: Platform::current().to_string(),
        arch: node_arch().to_owned(),
        versions,
        main: ProcessMetricsMain {
            rss_bytes: own.map_or(Number::ZERO, |own| {
                own.memory.working_set_size * Number::new(1024.0)
            }),
            heap_total_bytes: Number::ZERO,
            heap_used_bytes: Number::ZERO,
            external_bytes: Number::ZERO,
            array_buffers_bytes: Number::ZERO,
            descriptor_table: ProcessMetricsMainDescriptorTable {
                now: descriptors.read_now().into(),
                latest: probed.and_then(|(latest, _)| DescriptorReading::from(latest)),
                peak: probed.and_then(|(_, peak)| DescriptorReading::from(peak)),
                kinds,
            },
        },
        processes,
    }
}
