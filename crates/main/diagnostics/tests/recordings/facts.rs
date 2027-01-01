//! Descriptors, the Linux zygote, reloads of a dead page, and holds of the database.

use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::node_path::WorkingDirectory;
use kangentic_diagnostics::crashes::debug_dump::{DebugDumpFacts, resolve_debug_dump_directory};
use kangentic_diagnostics::crashes::renderer_recovery::{
    RendererReloadGate, format_host_memory_detail_line, is_recoverable_renderer_death,
};
use kangentic_diagnostics::gpu::linux_gpu_zygote::{
    LinuxGpuZygoteProbe, find_unsandboxed_zygote_pid, parse_proc_stat, read_zygote_state,
};
use kangentic_diagnostics::lag::sqlite_busy::{
    PtyHostHeld, RetrievalWriteHolds, bucket_write_hold,
};
use kangentic_diagnostics::memory::descriptor_table::{
    DescriptorTable, Descriptors, TableReading, bucket_descriptor_reading, bucket_uptime,
    classify_descriptor_link,
};
use kangentic_shared_types::{DescriptorKind, DescriptorReading, HostMemorySample, Number};
use serde_json::{Value, json};

use crate::lines::Lines;
use crate::load;
use crate::memory::MemoryFiles;

type Links = IndexMap<String, Option<String>>;

fn reading(recorded: &Value) -> TableReading {
    match recorded {
        Value::Null => TableReading::Unknown,
        Value::String(_) => TableReading::Full,
        number => TableReading::Free(number.as_u64().unwrap().try_into().unwrap()),
    }
}

/// A table that answers what a step of a case says.
pub struct FakeTable {
    platform: Platform,
    reading: Mutex<TableReading>,
    uptime: Mutex<f64>,
    links: Mutex<Option<Links>>,
    listed: Mutex<u32>,
}

impl FakeTable {
    pub fn new(platform: Platform) -> Arc<Self> {
        Arc::new(Self {
            platform,
            reading: Mutex::default(),
            uptime: Mutex::default(),
            links: Mutex::new(Some(Links::new())),
            listed: Mutex::default(),
        })
    }
}

impl Descriptors for FakeTable {
    fn platform(&self) -> Platform {
        self.platform
    }

    fn uptime_seconds(&self) -> f64 {
        *self.uptime.lock().unwrap()
    }

    fn lowest_free(&self) -> TableReading {
        *self.reading.lock().unwrap()
    }

    fn listed(&self) -> Option<Vec<String>> {
        *self.listed.lock().unwrap() += 1;
        let links = self.links.lock().unwrap();
        Some(links.as_ref()?.keys().cloned().collect())
    }

    fn link_target(&self, name: &str) -> Option<String> {
        self.links.lock().unwrap().as_ref()?[name].clone()
    }

    /// The case of the original's test: the number of the entry stands for what it is.
    fn stat_kind(&self, name: &str) -> Option<DescriptorKind> {
        match name {
            "0" | "1" => Some(DescriptorKind::CharDevice),
            "3" | "4" => Some(DescriptorKind::Socket),
            "5" => Some(DescriptorKind::Pipe),
            "6" => Some(DescriptorKind::File),
            "7" => Some(DescriptorKind::Other),
            _ => None,
        }
    }
}

#[test]
fn buckets_a_reading_an_uptime_and_a_hold() {
    for case in load("descriptor-reading-bucket") {
        case.assert_returns(&bucket_descriptor_reading(reading(&case.argument(0))));
    }
    for case in load("uptime-bucket") {
        case.assert_returns(&bucket_uptime(case.argument(0)));
    }
    for case in load("write-hold-bucket") {
        case.assert_returns(&bucket_write_hold(case.argument(0)));
    }
}

#[test]
fn tells_a_descriptor_by_its_link() {
    for case in load("descriptor-link-kind") {
        case.assert_returns(&classify_descriptor_link(&case.argument::<String>(0)));
    }
}

#[test]
fn keeps_the_last_reading_and_the_peak_and_reports_the_first_high_one() {
    for case in load("descriptor-probe") {
        let (readings, uptimes): (Vec<Value>, Vec<f64>) = (case.argument(0), case.argument(1));
        let fake = FakeTable::new(Platform::Linux);
        let table = DescriptorTable::new(fake.clone());
        let step = |(index, recorded): (usize, &Value)| {
            *fake.reading.lock().unwrap() = reading(recorded);
            *fake.uptime.lock().unwrap() = uptimes[index.min(uptimes.len() - 1)];
            let mut happened = Vec::new();
            table.tick(|tags| happened.push(format!("report {}", json!(tags))));
            if std::mem::take(&mut *fake.listed.lock().unwrap()) > 0 {
                happened.insert(0, "kinds".to_owned());
            }
            let (latest, peak) = table.reading().unwrap();
            let mut tags = table.context();
            tags.shift_remove("at_report");
            json!({
                "latest": DescriptorReading::from(latest),
                "peak": DescriptorReading::from(peak),
                "tags": tags,
                "happened": happened,
            })
        };
        case.assert_returns(&readings.iter().enumerate().map(step).collect::<Vec<_>>());
    }
}

#[test]
fn a_report_says_when_the_terminals_run_in_main_and_what_is_free_now() {
    let fake = FakeTable::new(Platform::Linux);
    let table = DescriptorTable::new(fake.clone());
    assert_eq!(table.reading(), None);
    *fake.reading.lock().unwrap() = TableReading::Full;
    let expected = |in_main: &str| {
        json!({
            "descriptor_latest": "unknown",
            "descriptor_peak": "unknown",
            "uptime": "<10m",
            "pty_host_in_main": in_main,
            "at_report": "full",
        })
    };
    assert_eq!(json!(table.context()), expected("false"));
    table.mark_pty_host_running_in_main();
    assert_eq!(json!(table.context()), expected("true"));
}

#[tokio::test(start_paused = true)]
async fn reads_at_the_start_and_every_five_minutes_until_dropped() {
    let lines = Lines::default();
    let _logged = lines.listen();
    let fake = FakeTable::new(Platform::Linux);
    *fake.reading.lock().unwrap() = TableReading::Free(10);
    let table = Arc::new(DescriptorTable::new(fake.clone()));
    let reported = Arc::new(Mutex::new(0));
    let probe = table.start({
        let reported = Arc::clone(&reported);
        move |_| *reported.lock().unwrap() += 1
    });
    assert_eq!(
        table.reading(),
        Some((TableReading::Free(10), TableReading::Free(10)))
    );
    *fake.reading.lock().unwrap() = TableReading::Free(5000);
    tokio::time::sleep(std::time::Duration::from_secs(299)).await;
    assert_eq!(*reported.lock().unwrap(), 0);
    tokio::time::sleep(std::time::Duration::from_secs(602)).await;
    assert_eq!(*reported.lock().unwrap(), 1);
    assert_eq!(lines.take("file descriptors after").len(), 1);
    assert_eq!(
        table.reading(),
        Some((TableReading::Free(5000), TableReading::Free(5000)))
    );
    drop(probe);
    assert_eq!(table.reading(), None);
}

#[tokio::test(start_paused = true)]
async fn the_end_of_an_older_watch_leaves_the_newer_one_its_reading() {
    let fake = FakeTable::new(Platform::Linux);
    *fake.reading.lock().unwrap() = TableReading::Free(10);
    let table = Arc::new(DescriptorTable::new(fake));
    let older = table.start(|_| ());
    let newer = table.start(|_| ());
    drop(older);
    let reading = TableReading::Free(10);
    assert_eq!(table.reading(), Some((reading, reading)));
    drop(newer);
    assert_eq!(table.reading(), None);
}

#[test]
fn counts_what_is_open_by_kind() {
    for case in load("linux-descriptor-kinds") {
        let fake = FakeTable::new(Platform::Linux);
        *fake.links.lock().unwrap() = case.argument(0);
        case.assert_returns(&DescriptorTable::new(fake).kinds_now());
    }
    let mac = FakeTable::new(Platform::MacOs);
    let names = ["0", "1", "3", "4", "5", "6", "7", "9"];
    *mac.links.lock().unwrap() = Some(names.map(|name| (name.to_owned(), None)).into());
    let counts = DescriptorTable::new(mac).kinds_now().unwrap();
    let count = |kind| counts[&kind];
    assert_eq!(count(DescriptorKind::Socket), 2.0);
    assert_eq!(count(DescriptorKind::Pipe), 1.0);
    assert_eq!(count(DescriptorKind::CharDevice), 2.0);
    assert_eq!(count(DescriptorKind::File), 1.0);
    assert_eq!(count(DescriptorKind::Other), 1.0);
    assert_eq!(count(DescriptorKind::Eventfd), 0.0);
}

#[test]
fn a_report_falls_back_to_the_breakdown_kept_before_the_table_was_full() {
    for case in load("descriptor-kinds-context") {
        let on_windows = case.argument::<String>(1) == "win32";
        let fake = FakeTable::new(if on_windows {
            Platform::Windows
        } else {
            Platform::Linux
        });
        *fake.uptime.lock().unwrap() = 26.0 * 3600.0;
        let table = DescriptorTable::new(fake.clone());
        let steps: Vec<Option<Links>> = case.argument(0);
        let step = |links| {
            *fake.links.lock().unwrap() = links;
            table.kinds_context()
        };
        case.assert_returns(&steps.into_iter().map(step).collect::<Vec<_>>());
    }
    for case in load("kept-descriptor-kinds") {
        let fake = FakeTable::new(Platform::Linux);
        let table = DescriptorTable::new(fake.clone());
        let sockets = 0..case.argument::<u32>(0);
        let links = sockets.map(|name| (name.to_string(), Some("socket:[1]".to_owned())));
        *fake.links.lock().unwrap() = Some(links.collect());
        *fake.uptime.lock().unwrap() = case.argument(1);
        table.refresh_kinds();
        *fake.links.lock().unwrap() = None;
        *fake.uptime.lock().unwrap() = 0.0;
        case.assert_returns(&table.kinds_context());
    }
}

#[test]
fn reads_the_zygote_from_proc() {
    for case in load("proc-stat") {
        case.assert_returns(&parse_proc_stat(&case.argument::<String>(0)));
    }
    for case in load("linux-gpu-zygote") {
        let files = Arc::new(MemoryFiles::new(case.files()));
        let browser_pid = case.argument(1);
        let probe = LinuxGpuZygoteProbe::new(files.clone(), browser_pid, "/proc");
        if case.argument(2) {
            probe.discover();
        }
        case.assert_returns(&json!({
            "found": find_unsandboxed_zygote_pid(&*files, "/proc", browser_pid),
            "state": read_zygote_state(&*files, "/proc", 3041, browser_pid),
            "snapshot": probe.snapshot(),
        }));
    }
}

#[test]
fn remembers_a_zygote_that_dies_later() {
    let cases = load("linux-gpu-zygote");
    let mut proc = cases[0].files().clone();
    let files = Arc::new(MemoryFiles::new(&proc));
    let probe = LinuxGpuZygoteProbe::new(files.clone(), 3037, "/proc");
    probe.discover();
    kangentic_agent_common::files::Files::remove_tree(&*files, "/proc/3041").unwrap();
    probe.discover();
    assert_eq!(json!(probe.snapshot().zygote), "dead");
    // A folder where the file should be is no sign of death.
    proc.remove("/proc/3041/stat");
    proc.insert("/proc/3041/stat/odd".to_owned(), String::new());
    let state = read_zygote_state(&MemoryFiles::new(&proc), "/proc", 3041, 3037);
    assert_eq!(json!(state), "unknown");
}

#[test]
fn decides_on_a_dead_page() {
    for case in load("recoverable-renderer-death") {
        case.assert_returns(&is_recoverable_renderer_death(&case.argument::<String>(0)));
    }
    for case in load("renderer-reload-gate") {
        let gate = RendererReloadGate::default();
        let times: Vec<i64> = case.argument(0);
        case.assert_returns(
            &times
                .into_iter()
                .map(|time| gate.try_reload(time))
                .collect::<Vec<_>>(),
        );
    }
    for case in load("host-memory-detail-line") {
        let sample: Option<HostMemorySample> = case.argument(0);
        case.assert_returns(&format_host_memory_detail_line(sample.as_ref()));
    }
}

#[test]
fn says_who_held_the_database() {
    for case in load("retrieval-write-holds") {
        let holds = RetrievalWriteHolds::default();
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Value>>(0) {
            if let Some(held) = step["heldMs"].as_f64() {
                holds.record(held, step["at"].as_i64().unwrap());
                continue;
            }
            let now = step["askedAt"].as_i64().unwrap();
            let host = match step["ptyHost"].as_str() {
                Some("yes") => PtyHostHeld::Yes,
                Some("no") => PtyHostHeld::No,
                _ => PtyHostHeld::Unknown,
            };
            let longest = holds.longest_within(step["windowMs"].as_i64().unwrap(), now);
            answers.push(json!({
                "longest": longest.map(Number::new),
                "context": holds.busy_context(host, now),
            }));
        }
        case.assert_returns(&answers);
    }
    let holds = RetrievalWriteHolds::default();
    holds.record(f64::NAN, 0);
    holds.record(f64::INFINITY, 0);
    assert_eq!(holds.longest_within(1000, 0), None);
    holds.record(5.0, 0);
    holds.reset();
    assert_eq!(holds.longest_within(1000, 0), None);
}

struct NoDirectory;

impl WorkingDirectory for NoDirectory {
    fn working_directory(&self, _: Option<&str>) -> String {
        panic!("every folder of these cases is absolute")
    }
}

#[test]
fn names_the_folder_for_debug_snapshots() {
    let platforms = [("windows", Platform::Windows), ("linux", Platform::Linux)];
    for (name, platform) in platforms {
        for case in load(&format!("debug-dump-directory-{name}")) {
            let (root, data): (Option<String>, Option<String>) =
                (case.argument(1), case.argument(2));
            let facts = DebugDumpFacts {
                overlay_enabled: case.argument(0),
                project_root: root.as_deref(),
                data_directory: data.as_deref(),
            };
            case.assert_returns(&resolve_debug_dump_directory(facts, platform, &NoDirectory));
        }
    }
}
