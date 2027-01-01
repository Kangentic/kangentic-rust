//! The record of a dying GPU process, the computer's memory, and the census of who holds it.

use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt as _;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files as _;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_analytics::analytics::run_uptime::AtomicWriteJson;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_db_repositories::TaskRepository;
use kangentic_diagnostics::gpu::gpu_health::{
    EscalationReportContext, FeatureStatus, GpuHealth, GpuReportFacts, build_gpu_process_context,
    clear_gpu_escalation, gpu_ended_previous_run, is_escalation_from_current_run,
    read_pending_gpu_escalation, should_report_escalation, summarize_gpu_faults,
};
use kangentic_diagnostics::gpu::linux_gpu_zygote::{LinuxProcessSnapshot, ZygoteState};
use kangentic_diagnostics::gpu::webgl_availability::{
    WebglAvailabilityGate, read_gpu_graphics_status, resolve_webgl_availability,
};
use kangentic_diagnostics::memory::host_memory::{
    HostMemory, HostMemoryOptions, HostMemorySource, LowMemoryLatch, LowMemorySpells, MacPressure,
    MemoryCounters, MemoryHeadroom, memory_headroom, pressure_threshold, recovery_line,
    sample_host_memory, simulate_low_memory_sample,
};
use kangentic_diagnostics::memory::host_memory_census::{
    CensusReports, CensusTaskStanding, HOST_MEMORY_CENSUS_SEND_INTERVAL_MS,
    HostMemoryCensusOptions, HostMemoryCensusRequester, HostMemoryCensusSendRecord,
    HostMemoryCensusTaker, bucket_census, bucket_census_bytes, bucket_census_count,
    census_detail_lines, census_line, classify_task_across_open_projects, groups_of,
};
use kangentic_diagnostics::memory::process_metrics::{AppProcesses, get_process_metrics};
use kangentic_pty_output::process_tag::census::{
    CensusDetail, CensusSum, CensusTaggedSum, HostMemoryCensus, HostMemoryCensusRequest,
};
use kangentic_shared_types::{
    HostMemorySample, Number, ProcessMetricsProcess, ProcessMetricsVersions,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::facts::FakeTable;
use crate::lag::{HandClock, START_MS};
use crate::lines::Lines;
use crate::load;
use crate::memory::MemoryFiles;

const GPU_FILE: &str = "/config/kangentic/gpu-health.json";
const CENSUS_FILE: &str = "/config/kangentic/host-memory-census.json";

/// Writes as the original's `atomicWriteJson` does, without its second file.
fn write_json(files: &Arc<MemoryFiles>) -> AtomicWriteJson {
    let files = Arc::clone(files);
    Box::new(move |path, value| {
        let text = serde_json::to_string_pretty(value)? + "\n";
        files.write(&path.to_string_lossy(), text.as_bytes())
    })
}

pub fn no_atomic_write() -> AtomicWriteJson {
    Box::new(|_, _| Err(io::ErrorKind::PermissionDenied.into()))
}

#[derive(Default)]
pub struct Events(Mutex<Vec<Value>>);

impl UsageEvents for Events {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        self.0.lock().unwrap().push(json!([name, props]));
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

#[derive(Deserialize)]
struct Linux {
    zygote: String,
    #[serde(rename = "schedulingEntities")]
    scheduling_entities: Option<Number>,
    #[serde(rename = "maxUserProcesses")]
    max_user_processes: Option<String>,
}

impl From<Linux> for LinuxProcessSnapshot {
    fn from(linux: Linux) -> Self {
        Self {
            zygote: if linux.zygote == "dead" {
                ZygoteState::Dead
            } else {
                ZygoteState::Alive
            },
            scheduling_entities: linux.scheduling_entities,
            max_user_processes: linux.max_user_processes,
        }
    }
}

#[derive(Deserialize)]
struct GpuStep {
    #[serde(rename = "do")]
    act: String,
    at: i64,
    status: Option<FeatureStatus>,
    times: Option<i64>,
    every: Option<i64>,
    reason: Option<String>,
    code: Option<Number>,
    quit: Option<bool>,
    linux: Option<Linux>,
}

struct Gpu {
    files: Arc<MemoryFiles>,
    clock: Arc<HandClock>,
    events: Arc<Events>,
    health: GpuHealth,
}

fn gpu(files: MemoryFiles, atomic: fn(&Arc<MemoryFiles>) -> AtomicWriteJson) -> Gpu {
    let (files, clock, events) = (
        Arc::new(files),
        HandClock::new(),
        Arc::new(Events::default()),
    );
    let health = GpuHealth::new(
        files.clone(),
        atomic(&files),
        clock.clone(),
        events.clone(),
        GPU_FILE,
        "0.74.0",
    );
    Gpu {
        files,
        clock,
        events,
        health,
    }
}

#[test]
fn writes_the_gpu_record_after_each_step() {
    // The plain write leaves the same text.
    for atomic in [write_json, |_: &Arc<MemoryFiles>| no_atomic_write()] {
        for case in load("gpu-run") {
            let gpu = gpu(MemoryFiles::default(), atomic);
            let after_step = |step: GpuStep| {
                let linux = step.linux.map(LinuxProcessSnapshot::from);
                for index in 0..step.times.unwrap_or(1) {
                    gpu.clock
                        .set_now(START_MS + step.at + index * step.every.unwrap_or(0));
                    let status = step.status.clone();
                    if step.act == "mode" {
                        gpu.health.record_mode(status, || linux.clone());
                    } else {
                        let reason = step.reason.as_deref().unwrap();
                        let quit = step.quit == Some(true);
                        gpu.health
                            .record_process_gone(reason, step.code, status, quit);
                    }
                }
                gpu.files.left().remove(GPU_FILE)
            };
            let steps = case.argument::<Vec<GpuStep>>(0);
            case.assert_returns(&steps.into_iter().map(after_step).collect::<Vec<_>>());
        }
    }
}

/// The cases of `gpu-health.test.ts` about usage events.
#[test]
fn tells_usage_of_the_first_fault_and_of_a_crash_loop_once_a_run() {
    let gpu = gpu(MemoryFiles::default(), write_json);
    let die = |reason: &str, code: Option<i32>| {
        gpu.health
            .record_process_gone(reason, code.map(Number::from), None, false);
    };
    die("killed", Some(1));
    die("crashed", Some(0xc000_026b_u32 as i32));
    assert!(gpu.events.0.lock().unwrap().is_empty());
    for _ in 0..2 {
        die("crashed", None);
        die("abnormal-exit", Some(9));
        die("launch-failed", Some(18));
        die("crashed", Some(5));
        gpu.clock.set_now(START_MS + 5 * 60_000);
    }
    let event = |reason: &str, code: i32, phase: &str| json!(["gpu_process_gone", { "reason": reason, "exitCode": code, "phase": phase }]);
    let expected = [
        event("crashed", -1, "first"),
        event("launch-failed", 18, "latched"),
    ];
    assert_eq!(*gpu.events.0.lock().unwrap(), expected);
}

#[test]
fn a_quit_is_no_fault_and_five_quiet_minutes_start_the_count_again() {
    let gpu = gpu(MemoryFiles::default(), write_json);
    let die = |is_quitting: bool| {
        gpu.health
            .record_process_gone("crashed", Some(5.into()), None, is_quitting);
        std::mem::take(&mut *gpu.events.0.lock().unwrap()).len()
    };
    assert_eq!([die(true), die(true), die(true)], [0, 0, 0]);
    assert_eq!([die(false), die(false)], [1, 0]);
    gpu.clock.set_now(START_MS + 5 * 60_000);
    // The third fault of the run is the first of a new count.
    assert_eq!([die(false), die(false), die(false)], [0, 0, 1]);
}

#[test]
fn a_gpu_record_that_cannot_be_written_is_let_go() {
    let refuse = |_: &str, _: &str| Err(io::ErrorKind::PermissionDenied.into());
    let gpu = gpu(MemoryFiles::with_hook(refuse), write_json);
    gpu.health.record_process_gone("crashed", None, None, false);
    assert!(gpu.files.left().is_empty());
}

#[test]
fn reads_linux_only_after_the_gpu_was_given_up() {
    let gpu = gpu(MemoryFiles::default(), write_json);
    let status = |word: &str| {
        Some(FeatureStatus::from_iter([(
            "gpu_compositing".to_owned(),
            word.into(),
        )]))
    };
    let asked = AtomicBool::new(false);
    let ask = || {
        asked.store(true, Ordering::Relaxed);
        None
    };
    gpu.health.record_mode(status("enabled"), ask);
    gpu.health.record_mode(status("else"), ask);
    gpu.health.record_mode(None, ask);
    assert!(!asked.load(Ordering::Relaxed));
    gpu.health.record_mode(status("disabled_off"), ask);
    assert!(asked.load(Ordering::Relaxed));
}

fn with_gpu_file(text: &str) -> MemoryFiles {
    MemoryFiles::new(&BTreeMap::from([(GPU_FILE.to_owned(), text.to_owned())]))
}

#[test]
fn reads_a_gpu_record_whatever_is_in_it() {
    for case in load("gpu-record-read") {
        let files = with_gpu_file(&case.argument::<String>(0));
        case.assert_returns(&read_pending_gpu_escalation(&files, GPU_FILE));
    }
    assert!(read_pending_gpu_escalation(&MemoryFiles::default(), GPU_FILE).is_none());
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportContext {
    previous_run_exit: Option<String>,
    last_known_alive_at: Option<String>,
}

#[test]
fn judges_a_gpu_record_as_the_original_does() {
    for case in load("gpu-record-judged") {
        let files = with_gpu_file(&case.argument::<String>(0));
        let context = case.argument::<ReportContext>(1);
        let context = EscalationReportContext {
            previous_run_exit: context.previous_run_exit.as_deref(),
            last_known_alive_at: context.last_known_alive_at.as_deref(),
        };
        let judged = read_pending_gpu_escalation(&files, GPU_FILE).map(|record| {
            json!({
                "faults": summarize_gpu_faults(&record),
                "ended": gpu_ended_previous_run(&record, context),
                "reported": should_report_escalation(&record, context),
                "own": is_escalation_from_current_run(&record, &case.argument::<String>(2)),
            })
        });
        case.assert_returns(&judged);
    }
}

#[test]
fn describes_a_gpu_record_for_a_report() {
    for case in load("gpu-process-context") {
        let files = with_gpu_file(&case.argument::<String>(0));
        let facts = case.argument::<Value>(1);
        let facts = GpuReportFacts {
            feature_status_on_report: facts["featureStatusOnReport"].as_object().unwrap().clone(),
            previous_run_exit: facts["previousRunExit"].clone(),
            gpu_info_on_report: facts["gpuInfoOnReport"].clone(),
            killed_the_last_run: facts["killedTheLastRun"] == true,
            software_rendering_engaged: facts["softwareRenderingEngaged"] == true,
        };
        let record = read_pending_gpu_escalation(&files, GPU_FILE);
        case.assert_returns(&record.map(|record| build_gpu_process_context(&record, &facts)));
    }
}

#[test]
fn clears_the_gpu_record_that_was_reported() {
    for case in load("gpu-record-clear") {
        let files = case
            .argument::<Option<String>>(0)
            .map_or_else(MemoryFiles::default, |text| with_gpu_file(&text));
        clear_gpu_escalation(
            &files,
            GPU_FILE,
            case.argument::<Option<String>>(1).as_deref(),
        );
        case.assert_returns(&files.left().contains_key(GPU_FILE));
    }
}

#[test]
fn knows_the_words_that_mean_no_webgl() {
    for case in load("webgl-availability") {
        let webgl = resolve_webgl_availability(case.argument::<Option<String>>(0).as_deref());
        case.assert_returns(&json!({ "available": webgl.is_available, "status": webgl.status }));
    }
}

/// The cases of `gpu-health.test.ts` about the gate.
#[tokio::test(start_paused = true)]
async fn webgl_waits_for_the_first_report_of_the_gpu() {
    let word = Arc::new(Mutex::new("disabled_off".to_owned()));
    let status = Arc::clone(&word);
    let gate = WebglAvailabilityGate::new(
        move || Some(status.lock().unwrap().clone()),
        Duration::from_secs(5),
    );
    let started = tokio::time::Instant::now();
    let late = gate.read().await;
    assert_eq!((late.is_available, late.status.as_str()), (true, "pending"));
    assert_eq!(started.elapsed(), Duration::from_secs(5));
    let (first, second, ()) = tokio::join!(gate.read(), gate.read(), async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        gate.note_gpu_report();
    });
    assert_eq!(
        (first.is_available, first.status.as_str()),
        (false, "disabled_off")
    );
    assert_eq!(first, second);
    assert_eq!(started.elapsed(), Duration::from_secs(6));
    // Later answers have the word of their own moment.
    *word.lock().unwrap() = "enabled".to_owned();
    gate.note_gpu_report();
    assert!(gate.read().await.is_available);
    assert_eq!(started.elapsed(), Duration::from_secs(6));
}

#[tokio::test(start_paused = true)]
async fn the_graphics_status_takes_the_notice_after_the_wait() {
    let gate = WebglAvailabilityGate::new(|| None, Duration::from_secs(5));
    let started = tokio::time::Instant::now();
    let software = read_gpu_graphics_status(true, &gate, || true).await;
    assert_eq!(
        json!(software),
        json!({ "softwareRendering": true, "webglAvailable": false, "webglFeatureStatus": "software-rendering", "noticePending": true })
    );
    assert_eq!(started.elapsed(), Duration::ZERO);
    let taken_after = Mutex::new(Duration::ZERO);
    let hardware = read_gpu_graphics_status(false, &gate, || {
        *taken_after.lock().unwrap() = started.elapsed();
        false
    });
    assert_eq!(
        json!(hardware.await),
        json!({ "softwareRendering": false, "webglAvailable": true, "webglFeatureStatus": "pending", "noticePending": false })
    );
    assert_eq!(*taken_after.lock().unwrap(), Duration::from_secs(5));
}

/// A computer whose numbers the test sets.
pub struct FakeMemory {
    platform: Platform,
    counters: Mutex<Option<MemoryCounters>>,
    level: Mutex<Option<i32>>,
    percent: Mutex<Option<i32>>,
}

impl HostMemorySource for FakeMemory {
    fn platform(&self) -> Platform {
        self.platform
    }

    fn counters(&self) -> io::Result<MemoryCounters> {
        self.counters
            .lock()
            .unwrap()
            .ok_or_else(|| io::ErrorKind::Unsupported.into())
    }

    fn pressure_level(&self) -> Option<i32> {
        *self.level.lock().unwrap()
    }

    fn free_percent(&self) -> Option<i32> {
        *self.percent.lock().unwrap()
    }
}

pub struct Processes(pub Vec<ProcessMetricsProcess>);

impl AppProcesses for Processes {
    fn list(&self) -> Vec<ProcessMetricsProcess> {
        self.0.clone()
    }
}

fn process(pid: u32, private_bytes: Option<Number>) -> ProcessMetricsProcess {
    let mut process = json!({
        "pid": pid, "type": "Browser", "cpu": { "percentCPUUsage": 1.5 },
        "memory": { "workingSetSize": 100, "peakWorkingSetSize": 200 }, "creationTime": 555,
    });
    if let Some(private_bytes) = private_bytes {
        process["memory"]["privateBytes"] = json!(private_bytes);
    }
    serde_json::from_value(process).unwrap()
}

fn counters_of(recorded: &Value) -> MemoryCounters {
    let number = |name: &str| recorded.get(name).and_then(Value::as_f64).map(Number::new);
    MemoryCounters {
        total: number("total").unwrap(),
        free: number("free").unwrap(),
        available: number("available"),
        swap_total: number("swapTotal"),
        swap_free: number("swapFree"),
    }
}

fn headroom_json(headroom: MemoryHeadroom) -> Value {
    match headroom {
        MemoryHeadroom::Bytes { remaining, limit } => {
            json!({ "kind": "bytes", "remainingBytes": Number::new(remaining), "limitBytes": Number::new(limit) })
        }
        MemoryHeadroom::Level { is_low } => json!({ "kind": "level", "low": is_low }),
    }
}

fn headroom_from(recorded: &Value) -> Option<MemoryHeadroom> {
    match recorded["kind"].as_str()? {
        "bytes" => Some(MemoryHeadroom::Bytes {
            remaining: recorded["remainingBytes"].as_f64()?,
            limit: recorded["limitBytes"].as_f64()?,
        }),
        _ => Some(MemoryHeadroom::Level {
            is_low: recorded["low"] == true,
        }),
    }
}

#[test]
fn samples_the_memory_of_each_system() {
    let systems = [
        ("host-memory-windows", Platform::Windows),
        ("host-memory-linux", Platform::Linux),
        ("host-memory-macos", Platform::MacOs),
    ];
    for (fixture, platform) in systems {
        for case in load(fixture) {
            // The original has the percentage from the text of a program, which can be empty.
            let pressure = MacPressure {
                level: case.argument(1),
                free_percent: case.argument::<String>(2).parse().ok(),
            };
            let source = FakeMemory {
                platform,
                counters: Mutex::new(Some(counters_of(case.raw_argument(0).unwrap()))),
                level: Mutex::default(),
                percent: Mutex::default(),
            };
            let kilobytes = case.argument::<Vec<Option<Number>>>(3);
            let processes = Processes(
                kilobytes
                    .into_iter()
                    .map(|bytes| process(1, bytes))
                    .collect(),
            );
            let sessions = case.argument::<Option<Number>>(4);
            let sample =
                sample_host_memory(&source, pressure, START_MS, &processes, sessions).unwrap();
            case.assert_returns(&json!({
                "sample": sample,
                "headroom": memory_headroom(&sample).map(headroom_json),
                "low": simulate_low_memory_sample(&sample),
            }));
        }
    }
}

#[test]
fn draws_the_two_lines_of_low_memory() {
    for case in load("host-memory-lines") {
        let limit = case.argument::<f64>(0);
        let lines = [pressure_threshold(limit), recovery_line(limit)];
        case.assert_returns(&lines.map(Number::new));
    }
}

#[test]
fn follows_a_low_spell_with_the_original_lines() {
    for case in load("low-memory-spells") {
        let mut spells = LowMemorySpells::default();
        let track = |(at, headroom): (Number, Value)| {
            spells.track(headroom_from(&headroom), at.as_i64().unwrap())
        };
        let readings = case.argument::<Vec<(Number, Value)>>(0);
        case.assert_returns(&readings.into_iter().map(track).collect::<Vec<_>>());
    }
}

/// From `host-memory.test.ts`.
#[test]
fn a_missing_reading_leaves_the_latch_alone() {
    let bytes = |remaining: f64| {
        Some(MemoryHeadroom::Bytes {
            remaining,
            limit: 1e12,
        })
    };
    let mut latch = LowMemoryLatch::default();
    assert!(latch.update(bytes(1e9)));
    assert!(!latch.update(None));
    // Between the two lines, so it says what it said last.
    assert!(latch.update(bytes(3e9)));
    assert!(!latch.update(bytes(5e9)));
}

const GB_IN_KB: f64 = 1024.0 * 1024.0;

fn commit_left(gigabytes: f64) -> Option<MemoryCounters> {
    Some(MemoryCounters {
        total: Number::new(16.0 * GB_IN_KB),
        free: Number::new(8.0 * GB_IN_KB),
        available: None,
        swap_total: Some(Number::new(38.0 * GB_IN_KB)),
        swap_free: Some(Number::new(gigabytes * GB_IN_KB)),
    })
}

pub fn fake_windows(gigabytes: f64) -> Arc<FakeMemory> {
    Arc::new(FakeMemory {
        platform: Platform::Windows,
        counters: Mutex::new(commit_left(gigabytes)),
        level: Mutex::default(),
        percent: Mutex::default(),
    })
}

#[tokio::test(start_paused = true)]
async fn the_sampler_reads_once_a_minute_until_it_is_dropped() {
    let source = fake_windows(20.0);
    let clock = HandClock::new();
    let memory = Arc::new(HostMemory::new(source.clone(), clock.clone(), false));
    // A build for users never plays a low spell.
    memory.set_simulated_low(true);
    let told = Arc::new(Mutex::new(Vec::new()));
    let tell = |what: &'static str| {
        let told = Arc::clone(&told);
        Box::new(move |sample: &HostMemorySample| {
            let left = sample.commit_remaining_bytes.unwrap().get() / 1024.0 / GB_IN_KB;
            told.lock().unwrap().push((what, left));
        })
    };
    let sampler = memory.start(HostMemoryOptions {
        processes: Arc::new(Processes(Vec::new())),
        live_session_count: Box::new(|| Some(Number::new(2.0))),
        on_spell_start: tell("spell"),
        on_sample: tell("sample"),
    });
    tokio::time::sleep(Duration::from_millis(59_900)).await;
    assert!(memory.last_sample().is_none());
    let minute = Duration::from_secs(60);
    for counters in [
        commit_left(20.0),
        commit_left(1.0),
        None,
        commit_left(1.5),
        commit_left(9.0),
    ] {
        *source.counters.lock().unwrap() = counters;
        tokio::time::sleep(minute).await;
    }
    let last = memory.last_sample().unwrap();
    assert_eq!(last.live_session_count, Some(Some(Number::new(2.0))));
    drop(sampler);
    tokio::time::sleep(minute * 3).await;
    let expected = [
        ("sample", 20.0),
        ("spell", 1.0),
        ("sample", 1.0),
        ("sample", 1.5),
        ("sample", 9.0),
    ];
    assert_eq!(*told.lock().unwrap(), expected);
}

#[tokio::test(start_paused = true)]
async fn macos_is_heard_a_minute_late_and_for_two_minutes_at_most() {
    let source = Arc::new(FakeMemory {
        platform: Platform::MacOs,
        counters: Mutex::new(commit_left(20.0)),
        level: Mutex::new(Some(4)),
        percent: Mutex::new(Some(4)),
    });
    let clock = HandClock::new();
    let memory = Arc::new(HostMemory::new(source.clone(), clock.clone(), false));
    let _sampler = memory.start(HostMemoryOptions {
        processes: Arc::new(Processes(Vec::new())),
        live_session_count: Box::new(|| None),
        on_spell_start: Box::new(|_| {}),
        on_sample: Box::new(|_| {}),
    });
    // What the system says from now on, how long the next reading takes to come, and what that one holds.
    let mut now_ms = START_MS;
    for (says, waits_ms, expected) in [
        (Some(1), 60_000, Some(4)),
        (None, 60_000, Some(1)),
        (Some(2), 60_000, None),
        (Some(1), 120_000, Some(2)),
        (Some(1), 120_001, None),
    ] {
        *source.level.lock().unwrap() = says;
        *source.percent.lock().unwrap() = says;
        now_ms += waits_ms;
        clock.set_now(now_ms);
        tokio::time::sleep(Duration::from_secs(61)).await;
        let sample = memory.last_sample().unwrap();
        let expected = Some(expected.map(Number::from));
        assert_eq!(sample.memory_pressure_level, expected);
        assert_eq!(sample.memory_free_percent, expected);
    }
}

#[tokio::test(start_paused = true)]
async fn a_listener_that_panics_costs_one_reading() {
    let memory = Arc::new(HostMemory::new(fake_windows(20.0), HandClock::new(), false));
    let heard = Arc::new(Mutex::new(0));
    let count = Arc::clone(&heard);
    let _sampler = memory.start(HostMemoryOptions {
        processes: Arc::new(Processes(Vec::new())),
        live_session_count: Box::new(|| None),
        on_spell_start: Box::new(|_| {}),
        on_sample: Box::new(move |_| {
            let heard = {
                let mut heard = count.lock().unwrap();
                *heard += 1;
                *heard
            };
            assert_ne!(heard, 1, "the first reading is lost");
        }),
    });
    tokio::time::sleep(Duration::from_secs(185)).await;
    assert_eq!(*heard.lock().unwrap(), 3);
}

#[test]
fn a_played_spell_is_logged_and_its_listeners_get_the_real_reading() {
    let lines = Lines::default();
    let _logged = lines.listen();
    let memory = HostMemory::new(fake_windows(20.0), HandClock::new(), true);
    let left = Arc::new(Mutex::new(Vec::new()));
    let tell = || {
        let left = Arc::clone(&left);
        Box::new(move |sample: &HostMemorySample| {
            let remaining = sample.commit_remaining_bytes.unwrap().get();
            left.lock().unwrap().push(remaining / 1024.0 / GB_IN_KB);
        })
    };
    let options = HostMemoryOptions {
        processes: Arc::new(Processes(Vec::new())),
        live_session_count: Box::new(|| None),
        on_spell_start: tell(),
        on_sample: tell(),
    };
    let mut spells = LowMemorySpells::default();
    memory.tick(&mut spells, &options);
    assert!(lines.take("[host-memory]").is_empty());
    memory.set_simulated_low(true);
    memory.tick(&mut spells, &options);
    let line = "[host-memory] Memory reads low: 0.0 GB left of 38.0 GB.";
    assert_eq!(lines.take("[host-memory]"), [line]);
    assert_eq!(*left.lock().unwrap(), [20.0, 20.0, 20.0]);
}

#[test]
fn a_development_build_plays_a_low_spell() {
    let memory = HostMemory::new(fake_windows(20.0), HandClock::new(), true);
    let source = fake_windows(20.0);
    let sample = sample_host_memory(
        &*source,
        MacPressure::default(),
        START_MS,
        &Processes(Vec::new()),
        None,
    )
    .unwrap();
    assert_eq!(memory.as_read(&sample), sample);
    memory.set_simulated_low(true);
    assert_eq!(
        memory.as_read(&sample).commit_remaining_bytes,
        Some(Number::ZERO)
    );
}

#[test]
fn a_played_spell_and_a_real_one_do_not_end_each_other() {
    let lines = Lines::default();
    let _logged = lines.listen();
    let source = fake_windows(0.5);
    let memory = HostMemory::new(source.clone(), HandClock::new(), true);
    let options = HostMemoryOptions {
        processes: Arc::new(Processes(Vec::new())),
        live_session_count: Box::new(|| None),
        on_spell_start: Box::new(|_| {}),
        on_sample: Box::new(|_| {}),
    };
    let mut spells = LowMemorySpells::default();
    let mut said = |is_played: bool, gigabytes: f64| {
        *source.counters.lock().unwrap() = commit_left(gigabytes);
        memory.set_simulated_low(is_played);
        memory.tick(&mut spells, &options);
        lines.take("[host-memory]")
    };
    let line = "[host-memory] Memory reads low: 0.5 GB left of 38.0 GB.";
    assert_eq!(said(false, 0.5), [line]);
    let still_low = [(true, 0.5), (false, 0.5), (true, 20.0)];
    for (is_played, gigabytes) in still_low {
        assert!(said(is_played, gigabytes).is_empty());
    }
    let ended = said(false, 20.0);
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert!(ended[0].starts_with("[host-memory] Memory recovered"));
}

#[test]
fn puts_census_sums_into_words() {
    for case in load("census-buckets") {
        let value = case.argument::<f64>(0);
        // A count is a whole number. The recording has 0.4 and 0.5 for the bytes alone, and those count as 1-4.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "under 101"
        )]
        let count = value.ceil() as u32;
        let bytes = value * 1024.0 * 1024.0 * 1024.0;
        case.assert_returns(&[bucket_census_bytes(bytes), bucket_census_count(count)]);
    }
}

fn standing_of(task_id: &str) -> Result<CensusTaskStanding, Caught> {
    Ok(match task_id.get(..4) {
        Some("done") => CensusTaskStanding::Terminal,
        Some("gone") => CensusTaskStanding::Unknown,
        _ => CensusTaskStanding::MidBoard,
    })
}

#[test]
fn words_a_census_as_the_original_does() {
    for case in load("census-words") {
        let census = case.argument::<HostMemoryCensus>(0);
        let groups = groups_of(&census, standing_of).unwrap();
        let tags = bucket_census(&census, &groups);
        let line = census_line(&tags);
        let details = census_detail_lines(&census, &groups);
        case.assert_returns(&json!({ "tags": tags, "line": line, "details": details }));
    }
}

fn send_record(files: &Arc<MemoryFiles>, atomic: AtomicWriteJson) -> HostMemoryCensusSendRecord {
    HostMemoryCensusSendRecord::new(files.clone(), atomic, CENSUS_FILE)
}

#[test]
fn remembers_when_a_census_was_sent() {
    for case in load("census-send-record") {
        let files = Arc::new(MemoryFiles::default());
        if let Some(text) = case.argument::<Option<String>>(0) {
            files.write(CENSUS_FILE, text.as_bytes()).unwrap();
        }
        let sent = send_record(&files, write_json(&files));
        let at = |index| (case.argument::<Option<i64>>(index)).map(|at| START_MS + at);
        let first = sent.is_due(at(1).unwrap());
        if let Some(sent_at) = at(2) {
            sent.mark_sent(sent_at);
        }
        let again = sent.is_due(at(3).unwrap());
        case.assert_returns(&json!([first, again, files.left().remove(CENSUS_FILE)]));
    }
    // A run remembers it when the file cannot be written, and reads the file once.
    let files = Arc::new(MemoryFiles::default());
    let sent = send_record(&files, no_atomic_write());
    assert!(sent.is_due(START_MS));
    let text = r#"{"lastSentAt":"2026-11-24T04:00:00.000Z"}"#;
    files.write(CENSUS_FILE, text.as_bytes()).unwrap();
    assert!(sent.is_due(START_MS + 1));
    sent.mark_sent(START_MS);
    assert!(!sent.is_due(START_MS + 1));
}

/// Where the reports of the test go.
#[derive(Default)]
struct Told {
    reports: Mutex<Vec<Tags>>,
    scoped: Mutex<Vec<Tags>>,
    failures: Mutex<Vec<String>>,
    is_refused: AtomicBool,
}

impl CensusReports for Told {
    fn report(&self, tags: &Tags) -> bool {
        self.reports.lock().unwrap().push(tags.clone());
        !self.is_refused.load(Ordering::Relaxed)
    }

    fn keep_on_scope(&self, tags: &Tags) {
        self.scoped.lock().unwrap().push(tags.clone());
    }

    fn report_failure(&self, error: &Caught) {
        self.failures.lock().unwrap().push(error.to_string());
    }
}

impl Told {
    /// How many reports, how many on the scope, how many failures.
    fn counts(&self) -> (usize, usize, usize) {
        let failures = self.failures.lock().unwrap().len();
        (
            self.reports.lock().unwrap().len(),
            self.scoped.lock().unwrap().len(),
            failures,
        )
    }
}

struct Census {
    taker: Arc<HostMemoryCensusTaker>,
    told: Arc<Told>,
    clock: Arc<HandClock>,
    requests: Arc<Mutex<Vec<HostMemoryCensusRequest>>>,
}

type Answer = Arc<Mutex<Result<HostMemoryCensus, Caught>>>;

type Classify = fn(&str) -> Result<CensusTaskStanding, Caught>;

fn census_on(platform: Platform, answer: &Answer) -> Census {
    census_with(platform, answer, standing_of)
}

fn census_with(platform: Platform, answer: &Answer, classify: Classify) -> Census {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let (asked, answer) = (Arc::clone(&requests), Arc::clone(answer));
    let requester: HostMemoryCensusRequester = Arc::new(move |request, _| {
        asked.lock().unwrap().push(request);
        let answer = answer.lock().unwrap().clone();
        async move { answer }.boxed()
    });
    let (told, clock, files) = (
        Arc::new(Told::default()),
        HandClock::new(),
        Arc::new(MemoryFiles::default()),
    );
    let taker = HostMemoryCensusTaker::new(HostMemoryCensusOptions {
        platform,
        requester: Box::new(move || Some(requester.clone())),
        processes: Arc::new(Processes(vec![process(10, None), process(11, None)])),
        agent_process_names: Box::new(|| vec!["claude".to_owned()]),
        classify: Box::new(classify),
        reports: told.clone(),
        send_record: send_record(&files, write_json(&files)),
        clock: clock.clone(),
    });
    Census {
        taker: Arc::new(taker),
        told,
        clock,
        requests,
    }
}

fn answer(failed: bool) -> Answer {
    let census = HostMemoryCensus {
        other_same_user: CensusSum {
            bytes: 20 << 30,
            count: 300,
        },
        ..HostMemoryCensus::empty(true, failed)
    };
    Arc::new(Mutex::new(Ok(census)))
}

/// The cases of `host-memory-census-trigger.test.ts`.
#[tokio::test]
async fn sends_one_census_in_seven_days_and_keeps_each_on_the_scope() {
    let census = census_on(Platform::Windows, &answer(false));
    census.taker.on_spell_start().await;
    let request = HostMemoryCensusRequest {
        electron_pids: vec![10, 11],
        agent_process_names: vec!["claude".to_owned()],
    };
    assert_eq!(*census.requests.lock().unwrap(), [request]);
    assert_eq!(
        census.told.reports.lock().unwrap()[0]["other_same_user_gb"],
        "16-32"
    );
    census
        .clock
        .set_now(START_MS + HOST_MEMORY_CENSUS_SEND_INTERVAL_MS - 1);
    census.taker.on_spell_start().await;
    assert_eq!(census.told.counts(), (1, 2, 0));
    census
        .clock
        .set_now(START_MS + HOST_MEMORY_CENSUS_SEND_INTERVAL_MS);
    census.taker.on_spell_start().await;
    assert_eq!(census.told.counts(), (2, 3, 0));
}

#[tokio::test]
async fn a_report_that_was_not_sent_is_tried_at_the_next_spell() {
    for failed in [false, true] {
        let census = census_on(Platform::Windows, &answer(failed));
        census.told.is_refused.store(true, Ordering::Relaxed);
        census.taker.on_spell_start().await;
        census.told.is_refused.store(false, Ordering::Relaxed);
        census.taker.on_spell_start().await;
        census.taker.on_spell_start().await;
        assert_eq!(census.told.counts(), (2, 3, 0));
    }
}

#[tokio::test]
async fn a_failed_census_is_sent_once_and_the_next_good_one_is_still_due() {
    let answers = answer(true);
    let census = census_on(Platform::Windows, &answers);
    census.taker.on_spell_start().await;
    census.taker.on_spell_start().await;
    assert_eq!(census.told.counts(), (1, 2, 0));
    *answers.lock().unwrap() = answer(false).lock().unwrap().clone();
    census.taker.on_spell_start().await;
    let reports = census.told.reports.lock().unwrap();
    let words: Vec<_> = reports.iter().map(|tags| tags["census"].as_str()).collect();
    assert_eq!(words, ["failed", "ok"]);
}

#[tokio::test]
async fn a_census_that_gets_no_answer_is_a_failure_and_one_that_cannot_run_is_nothing() {
    let refused = Arc::new(Mutex::new(Err(Caught::named("Error", "host timed out"))));
    let census = census_on(Platform::Windows, &refused);
    census.taker.on_spell_start().await;
    assert_eq!(*census.told.failures.lock().unwrap(), ["host timed out"]);
    assert_eq!(census.told.counts(), (0, 0, 1));

    // So is one whose tasks cannot be looked up.
    let tagged = HostMemoryCensus {
        tagged: vec![CensusTaggedSum::default()],
        ..HostMemoryCensus::empty(true, false)
    };
    let tagged = Arc::new(Mutex::new(Ok(tagged)));
    let closed: Classify = |_| Err(Caught::named("Error", "database closed"));
    let census = census_with(Platform::Windows, &tagged, closed);
    census.taker.on_spell_start().await;
    assert_eq!(*census.told.failures.lock().unwrap(), ["database closed"]);
    assert_eq!(census.told.counts(), (0, 0, 1));

    let census = census_on(Platform::Linux, &answer(false));
    census.taker.on_spell_start().await;
    assert!(census.taker.measure().await.unwrap().is_none());
    assert!(census.requests.lock().unwrap().is_empty());

    let unsupported = Arc::new(Mutex::new(Ok(HostMemoryCensus::empty(false, false))));
    let census = census_on(Platform::Windows, &unsupported);
    census.taker.on_spell_start().await;
    assert_eq!(census.told.counts(), (0, 0, 0));
}

#[tokio::test]
async fn measures_when_asked_and_reports_nothing() {
    let census = census_on(Platform::Windows, &answer(false));
    let reading = census.taker.measure().await.unwrap().unwrap();
    assert_eq!(reading.tags["census"], "ok");
    assert_eq!(census.told.counts(), (0, 0, 0));
}

#[tokio::test]
async fn one_census_runs_at_a_time_and_one_that_is_given_up_frees_the_next() {
    let waiting = Arc::new(Mutex::new(Vec::<oneshot::Receiver<()>>::new()));
    let (release, released) = oneshot::channel();
    let (_never, never) = oneshot::channel();
    waiting.lock().unwrap().extend([never, released]);
    let held = Arc::clone(&waiting);
    let requester: HostMemoryCensusRequester = Arc::new(move |_, _| {
        let released = held.lock().unwrap().pop();
        async move {
            released.unwrap().await.unwrap();
            Ok(HostMemoryCensus::empty(true, false))
        }
        .boxed()
    });
    let files = Arc::new(MemoryFiles::default());
    let taker = HostMemoryCensusTaker::new(HostMemoryCensusOptions {
        platform: Platform::Windows,
        requester: Box::new(move || Some(requester.clone())),
        processes: Arc::new(Processes(Vec::new())),
        agent_process_names: Box::new(Vec::new),
        classify: Box::new(standing_of),
        reports: Arc::new(Told::default()),
        send_record: send_record(&files, write_json(&files)),
        clock: HandClock::new(),
    });
    let (first, second) = tokio::join!(taker.measure(), async {
        let second = taker.measure().await.unwrap();
        release.send(()).unwrap();
        second
    });
    assert!(first.unwrap().is_some() && second.is_none());
    // The next one waits for an answer that never comes, and is dropped.
    assert!(taker.measure().now_or_never().is_none());
    assert!(waiting.lock().unwrap().is_empty());
    waiting.lock().unwrap().push({
        let (release, released) = oneshot::channel();
        release.send(()).unwrap();
        released
    });
    assert!(taker.measure().await.unwrap().is_some());
}

#[test]
fn finds_where_the_card_of_a_process_is() {
    let databases = [
        project_in_memory(&SystemStamps).unwrap(),
        project_in_memory(&SystemStamps).unwrap(),
    ];
    let tasks = TaskRepository::new(&databases[1], &SystemStamps);
    let add = |column: &str| {
        let sql = "SELECT id FROM swimlanes WHERE name = ?1";
        let column: String = databases[1]
            .query_row(sql, [column], |row| row.get(0))
            .unwrap();
        let input = json!({ "title": "a", "description": "", "swimlane_id": column });
        tasks
            .create(serde_json::from_value(input).unwrap())
            .unwrap()
            .id
    };
    let (todo, done, middle, archived) = (
        add("To Do"),
        add("Done"),
        add("Executing"),
        add("Executing"),
    );
    tasks.archive(&archived).unwrap();
    let standing = |id: &str| classify_task_across_open_projects(&databases, id).unwrap();
    assert_eq!(standing(&todo), CensusTaskStanding::Terminal);
    assert_eq!(standing(&done), CensusTaskStanding::Terminal);
    assert_eq!(standing(&middle), CensusTaskStanding::MidBoard);
    assert_eq!(standing(&archived), CensusTaskStanding::Terminal);
    assert_eq!(standing("elsewhere"), CensusTaskStanding::Unknown);
}

#[test]
fn says_what_each_process_uses() {
    let processes = Processes(vec![
        process(1, None),
        process(std::process::id(), Some(Number::new(7.0))),
    ]);
    let versions = ProcessMetricsVersions {
        kangentic: "0.74.0".to_owned(),
        electron: String::new(),
        node: String::new(),
        chrome: "145".to_owned(),
    };
    let table = kangentic_diagnostics::memory::descriptor_table::DescriptorTable::new(
        FakeTable::new(Platform::Windows),
    );
    let metrics = get_process_metrics(
        &processes,
        &table,
        &*HandClock::new(),
        4321.5,
        versions.clone(),
    );
    assert_eq!(metrics.ts, "2026-11-24T04:00:00.000Z");
    assert_eq!(metrics.uptime_sec, 4321.5);
    assert_eq!(metrics.versions, versions);
    assert_eq!(metrics.main.rss_bytes, 102_400.0);
    assert_eq!(metrics.main.descriptor_table.latest, None);
    assert_eq!(metrics.processes, processes.0);
}

#[test]
fn a_thread_or_a_child_that_cannot_be_read_is_passed_over() {
    use kangentic_diagnostics::gpu::linux_gpu_zygote::find_unsandboxed_zygote_pid;

    let files = [
        ("/proc/7/task/7/children", "9 11"),
        ("/proc/7/task/8/stat", "8 (chrome) S 1"),
        (
            "/proc/11/cmdline",
            "chrome\0--type=zygote\0--no-zygote-sandbox\0",
        ),
    ];
    let files = files.map(|(path, text)| (path.to_owned(), text.to_owned()));
    let files = MemoryFiles::new(&files.into_iter().collect::<BTreeMap<_, _>>());
    assert_eq!(find_unsandboxed_zygote_pid(&files, "/proc", 7), Some(11));
}

#[test]
fn the_processor_has_the_name_node_gives_it() {
    let expected = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    let arch = std::hint::black_box(kangentic_diagnostics::memory::process_metrics::node_arch);
    assert_eq!(arch(), expected);
}

/// A developer reads which processes a task left, and gets nothing while the terminals do not run.
#[tokio::test]
async fn a_measured_census_writes_the_processes_of_each_task() {
    let tagged = CensusTaggedSum {
        task_id: "task-1".to_owned(),
        bytes: 3 << 20,
        count: 1,
        detail: vec![CensusDetail {
            label: "node".to_owned(),
            bytes: 3 << 20,
            predates_session: None,
            link_broken: false,
        }],
        ..CensusTaggedSum::default()
    };
    let answer = Arc::new(Mutex::new(Ok(HostMemoryCensus {
        tagged: vec![tagged],
        ..HostMemoryCensus::empty(true, false)
    })));
    let census = census_on(Platform::Windows, &answer);
    let lines = Lines::default();
    let _logged = lines.listen();
    let reading = census.taker.measure().await.unwrap().unwrap();
    assert_eq!(reading.detail_lines.len(), 1);
    assert_eq!(lines.take("census detail").len(), 1);

    let files = Arc::new(MemoryFiles::default());
    let taker = HostMemoryCensusTaker::new(HostMemoryCensusOptions {
        platform: Platform::Windows,
        requester: Box::new(|| None),
        processes: Arc::new(Processes(Vec::new())),
        agent_process_names: Box::new(Vec::new),
        classify: Box::new(standing_of),
        reports: Arc::new(Told::default()),
        send_record: send_record(&files, write_json(&files)),
        clock: HandClock::new(),
    });
    assert!(taker.measure().await.unwrap().is_none());
}
