//! Writes down each time the process that draws the screen dies, for the next start to report.
//!
//! When that process keeps failing, the browser engine ends the whole app at once, and a report on its way is
//! lost. The record on disk is what stays. So every death is written, and so is each step down to drawing
//! without the GPU, because some failures show as nothing else.
//!
//! Which deaths count is decided when the record is read. A death counts as a **fault** when its reason names
//! a failure of the process itself, and neither its exit code nor a quit that had begun explains it. A
//! Windows shutdown with the app open looks like a crash loop otherwise.

use std::path::Path;
use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kangentic_agent_common::files::Files;
use kangentic_analytics::analytics::run_uptime::AtomicWriteJson;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::clock::{MeasuringClock, iso_string};
use crate::gpu::linux_gpu_zygote::{LinuxProcessSnapshot, ZygoteState};
use crate::lock;

/// What the engine says of each thing it draws, word by word: `app.getGPUFeatureStatus()`. The words
/// `gpu_compositing` and `webgl` are the ones that matter here.
pub type FeatureStatus = Map<String, Value>;

/// This many faults make a crash loop. It is the engine's own limit for giving up on the GPU.
const MAX_CRASHES: u32 = 3;
/// After this long without a death the count starts again.
const DECAY_MS: i64 = 5 * 60_000;
const MAX_DEATHS: usize = 20;
const MAX_MODE_CHANGES: usize = 8;
/// The reason of a record with a fallback and no death.
const HARDWARE_FALLBACK_REASON: &str = "hardware-fallback";
/// A death this short before a fallback explains it.
const FALLBACK_EXPLAINED_BY_DEATH_MS: i64 = 5_000;
/// A fault this close to the last sign of life is part of how the run ended. Such a sign comes once a minute.
const DEATH_NEAR_RUN_END_MS: i64 = 90_000;

const FAULT_REASONS: [&str; 4] = [
    "crashed",
    "abnormal-exit",
    "launch-failed",
    "integrity-failure",
];

/// Exit codes of Windows that say the session or its console was ending: `STATUS_DLL_INIT_FAILED_LOGOFF`,
/// `DBG_TERMINATE_PROCESS` and `STATUS_CONTROL_C_EXIT`.
const SESSION_TEARDOWN_EXIT_CODES: [f64; 3] = [
    0xc000_026b_u32 as f64,
    0x4001_0004_u32 as f64,
    0xc000_013a_u32 as f64,
];

/// One death. The words say how the screen was drawn after it, not before.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuDeathRecord {
    pub reason: String,
    pub exit_code: Option<Number>,
    pub at: String,
    pub compositing: String,
    pub webgl: String,
    /// The app had begun to quit. Left out otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub quit_begun: bool,
}

/// One step down, away from drawing on the GPU.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GpuModeChangeRecord {
    pub at: String,
    pub compositing: String,
    pub webgl: String,
    /// Only on Linux.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linux: Option<LinuxProcessSnapshot>,
}

/// What the file holds: the latest run of deaths, and every step down of the app's run.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuEscalationRecord {
    /// Of the latest death.
    pub reason: String,
    pub exit_code: Option<Number>,
    /// Every death, also those that `deaths` has no room for.
    pub count: Number,
    pub first_at: String,
    pub last_at: String,
    pub app_version: String,
    pub feature_status: FeatureStatus,
    pub deaths: Vec<GpuDeathRecord>,
    pub mode_changes: Vec<GpuModeChangeRecord>,
}

fn word(status: &FeatureStatus, name: &str) -> Option<String> {
    status.get(name)?.as_str().map(str::to_owned)
}

fn unknown() -> String {
    "unknown".to_owned()
}

#[derive(Default)]
struct State {
    crash_count: u32,
    fault_count: u32,
    first_crash_at: Option<i64>,
    last_crash_at: Option<i64>,
    deaths: Vec<GpuDeathRecord>,
    has_tracked_first: bool,
    has_tracked_latched: bool,
    was_on_hardware: bool,
    /// The status of the last step down that was written, as text.
    last_change: Option<String>,
    mode_changes: Vec<GpuModeChangeRecord>,
    first_change_at: Option<i64>,
    last_change_at: Option<i64>,
}

/// Writes the record of this run. The app makes one.
pub struct GpuHealth {
    files: Arc<dyn Files>,
    atomic_write_json: AtomicWriteJson,
    clock: Arc<dyn MeasuringClock>,
    usage: Arc<dyn UsageEvents>,
    /// `<configDir>/gpu-health.json`
    path: String,
    app_version: String,
    /// Held from a change of the state until it is on disk, so an older record never replaces a newer one.
    recording: Mutex<()>,
    state: Mutex<State>,
}

/// Adds an entry, and drops one from the middle when there are too many: the first ones say what failed and
/// the last where it ended.
fn append_keeping_ends<T>(list: &mut Vec<T>, entry: T, maximum: usize) {
    list.push(entry);
    if list.len() > maximum {
        list.remove(maximum / 2);
    }
}

impl GpuHealth {
    #[must_use]
    pub fn new(
        files: Arc<dyn Files>,
        atomic_write_json: AtomicWriteJson,
        clock: Arc<dyn MeasuringClock>,
        usage: Arc<dyn UsageEvents>,
        path: &str,
        app_version: &str,
    ) -> Self {
        Self {
            files,
            atomic_write_json,
            clock,
            usage,
            path: path.to_owned(),
            app_version: app_version.to_owned(),
            recording: Mutex::default(),
            state: Mutex::default(),
        }
    }

    /// `recordGpuProcessGone(...)`: writes a death. Never call it for a clean exit. `feature_status` is `None`
    /// when it could not be read.
    pub fn record_process_gone(
        &self,
        reason: &str,
        exit_code: Option<Number>,
        feature_status: Option<FeatureStatus>,
        quit_begun: bool,
    ) {
        let _recording = lock(&self.recording);
        let now_ms = self.clock.now_ms();
        let status = feature_status.unwrap_or_default();
        let death = GpuDeathRecord {
            reason: reason.to_owned(),
            exit_code,
            at: iso_string(now_ms),
            compositing: word(&status, "gpu_compositing").unwrap_or_else(unknown),
            webgl: word(&status, "webgl").unwrap_or_else(unknown),
            quit_begun,
        };
        let mut phases = Vec::new();
        let record = {
            let state = &mut *lock(&self.state);
            if state
                .last_crash_at
                .is_some_and(|last| now_ms - last >= DECAY_MS)
            {
                state.crash_count = 0;
                state.fault_count = 0;
                state.first_crash_at = None;
                state.deaths.clear();
            }
            state.crash_count += 1;
            state.first_crash_at.get_or_insert(now_ms);
            state.last_crash_at = Some(now_ms);
            // Two events in a run at most, and none for a death that is no fault.
            if is_gpu_fault_death(&death) {
                state.fault_count += 1;
                if !std::mem::replace(&mut state.has_tracked_first, true) {
                    phases.push("first");
                }
                if state.fault_count >= MAX_CRASHES
                    && !std::mem::replace(&mut state.has_tracked_latched, true)
                {
                    phases.push("latched");
                }
            }
            append_keeping_ends(&mut state.deaths, death, MAX_DEATHS);
            self.record_of(state, status)
        };
        for phase in phases {
            let props = UmamiProps::from([
                ("reason".to_owned(), reason.into()),
                (
                    "exitCode".to_owned(),
                    exit_code.unwrap_or(Number::new(-1.0)).into(),
                ),
                ("phase".to_owned(), phase.into()),
            ]);
            self.usage.track_event("gpu_process_gone", Some(props));
        }
        self.write(record);
    }

    /// `recordGpuModeObservation(...)`: call it each time the engine says that its GPU status changed. It
    /// writes when the app drew on the GPU before and now does not, or when that status changes again. On
    /// Linux it also writes when the GPU's zygote is dead, which `linux` says. It is asked only then.
    pub fn record_mode(
        &self,
        feature_status: Option<FeatureStatus>,
        linux: impl FnOnce() -> Option<LinuxProcessSnapshot>,
    ) {
        let Some(status) = feature_status else { return };
        let Some(compositing) = word(&status, "gpu_compositing") else {
            return;
        };
        if compositing.starts_with("enabled") {
            let mut state = lock(&self.state);
            state.was_on_hardware = true;
            state.last_change = None;
            return;
        }
        if !compositing.starts_with("disabled") && !compositing.starts_with("unavailable") {
            return;
        }
        let linux = linux();
        let _recording = lock(&self.recording);
        let is_zygote_dead = linux
            .as_ref()
            .is_some_and(|linux| linux.zygote == ZygoteState::Dead);
        let now_ms = self.clock.now_ms();
        let record = {
            let state = &mut *lock(&self.state);
            if !state.was_on_hardware && !is_zygote_dead {
                return;
            }
            // The whole status, because two steps down can have the same word for compositing.
            let mut members: Vec<_> = status.iter().collect();
            members.sort_by(|left, right| js::compare_units(left.0, right.0));
            let signature = json!(members).to_string();
            if state.last_change.as_ref() == Some(&signature) {
                return;
            }
            state.last_change = Some(signature);
            state.first_change_at.get_or_insert(now_ms);
            state.last_change_at = Some(now_ms);
            let change = GpuModeChangeRecord {
                at: iso_string(now_ms),
                compositing,
                webgl: word(&status, "webgl").unwrap_or_else(unknown),
                linux,
            };
            append_keeping_ends(&mut state.mode_changes, change, MAX_MODE_CHANGES);
            // Old deaths stay here. They may be a crash loop the next start has to report.
            self.record_of(state, status)
        };
        self.write(record);
    }

    fn record_of(&self, state: &State, feature_status: FeatureStatus) -> GpuEscalationRecord {
        let times = [
            state.first_crash_at,
            state.last_crash_at,
            state.first_change_at,
            state.last_change_at,
        ];
        let times = || times.into_iter().flatten();
        let latest = state.deaths.last();
        GpuEscalationRecord {
            reason: latest.map_or_else(
                || HARDWARE_FALLBACK_REASON.to_owned(),
                |death| death.reason.clone(),
            ),
            exit_code: latest.and_then(|death| death.exit_code),
            count: state.crash_count.into(),
            first_at: times().min().map(iso_string).unwrap_or_default(),
            last_at: times().max().map(iso_string).unwrap_or_default(),
            app_version: self.app_version.clone(),
            feature_status,
            deaths: state.deaths.clone(),
            mode_changes: state.mode_changes.clone(),
        }
    }

    /// A folder that cannot be written costs this one record.
    fn write(&self, record: GpuEscalationRecord) {
        let path = Path::new(&self.path);
        let folder = path.parent().unwrap_or(Path::new("."));
        if self
            .files
            .create_directories(&folder.to_string_lossy())
            .is_err()
        {
            return;
        }
        let record = serde_json::to_value(record).unwrap_or_default();
        if (self.atomic_write_json)(path, &record).is_err() {
            let text = js::stringify_pretty(&record) + "\n";
            // Both ways failed then, and only this record is lost.
            let _ = self.files.write(&self.path, text.as_bytes());
        }
    }
}

fn text(value: &Value, name: &str) -> Option<String> {
    value.get(name)?.as_str().map(str::to_owned)
}

fn number(value: &Value, name: &str) -> Option<Number> {
    value.get(name)?.as_f64().map(Number::new)
}

fn list<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value
        .get(name)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn read_linux(value: &Value) -> Option<LinuxProcessSnapshot> {
    let snapshot = value.get("linux").filter(|linux| linux.is_object())?;
    let states = [ZygoteState::Alive, ZygoteState::Dead];
    let zygote = text(snapshot, "zygote");
    Some(LinuxProcessSnapshot {
        zygote: (states.into_iter())
            .find(|state| zygote.as_deref() == Some(state.as_str()))
            .unwrap_or(ZygoteState::Unknown),
        scheduling_entities: number(snapshot, "schedulingEntities"),
        max_user_processes: text(snapshot, "maxUserProcesses"),
    })
}

fn read_death(value: &Value) -> Option<GpuDeathRecord> {
    Some(GpuDeathRecord {
        reason: text(value, "reason")?,
        exit_code: number(value, "exitCode"),
        at: text(value, "at")?,
        compositing: text(value, "compositing").unwrap_or_else(unknown),
        webgl: text(value, "webgl").unwrap_or_else(unknown),
        quit_begun: value.get("quitBegun") == Some(&Value::Bool(true)),
    })
}

fn read_mode_change(value: &Value) -> Option<GpuModeChangeRecord> {
    Some(GpuModeChangeRecord {
        at: text(value, "at")?,
        compositing: text(value, "compositing").unwrap_or_else(unknown),
        webgl: text(value, "webgl").unwrap_or_else(unknown),
        linux: read_linux(value),
    })
}

/// `readPendingGpuEscalation(filePath)`: what an earlier run left. `None` when there is nothing, or nothing
/// that can be read. What is missing inside a record that can be read is filled in.
#[must_use]
pub fn read_pending_gpu_escalation(files: &dyn Files, path: &str) -> Option<GpuEscalationRecord> {
    let record: Value = serde_json::from_str(&files.read_text(path).ok()?).ok()?;
    Some(GpuEscalationRecord {
        reason: text(&record, "reason")?,
        exit_code: number(&record, "exitCode"),
        count: number(&record, "count")?,
        first_at: text(&record, "firstAt")?,
        last_at: text(&record, "lastAt")?,
        app_version: text(&record, "appVersion")?,
        feature_status: (record.get("featureStatus").and_then(Value::as_object))
            .cloned()
            .unwrap_or_default(),
        deaths: list(&record, "deaths")
            .iter()
            .filter_map(read_death)
            .collect(),
        mode_changes: list(&record, "modeChanges")
            .iter()
            .filter_map(read_mode_change)
            .collect(),
    })
}

/// `clearGpuEscalation(filePath, { onlyIfLastAt })`: removes the record once it was reported. `reported_last_at`
/// is the `last_at` of the one that was, so a newer one stays.
pub fn clear_gpu_escalation(files: &dyn Files, path: &str, reported_last_at: Option<&str>) {
    if let Some(last_at) = reported_last_at
        && read_pending_gpu_escalation(files, path).is_some_and(|record| record.last_at != last_at)
    {
        return;
    }
    // One that stays is read again at the next start, and may be reported twice.
    let _ = files.remove_file(path);
}

/// The time of a record, which this app wrote and which names its zone.
fn time_of(text: &str) -> Option<i64> {
    js::parse_date(text, &TimeZone::UTC)
}

/// `isEscalationFromCurrentRun(record, processStartIso)`: whether the run that asks wrote the record itself.
/// Leave such a record for the next start.
#[must_use]
pub fn is_escalation_from_current_run(record: &GpuEscalationRecord, process_start: &str) -> bool {
    let times = time_of(&record.last_at).zip(time_of(process_start));
    times.is_some_and(|(last_at, started)| last_at >= started)
}

/// `isGpuFaultDeath(death)`: whether the GPU process itself failed.
#[must_use]
pub fn is_gpu_fault_death(death: &GpuDeathRecord) -> bool {
    is_gpu_fault(&death.reason, death.exit_code, death.quit_begun)
}

/// [`is_gpu_fault_death`], for a death that has no record yet.
#[must_use]
pub fn is_gpu_fault(reason: &str, exit_code: Option<Number>, quit_begun: bool) -> bool {
    // A record has the code with a sign, and `>>> 0` takes the sign off.
    let is_teardown = |code: Number| {
        SESSION_TEARDOWN_EXIT_CODES.contains(&code.get().trunc().rem_euclid(4_294_967_296.0))
    };
    !quit_begun && FAULT_REASONS.contains(&reason) && !exit_code.is_some_and(is_teardown)
}

/// The part of a record that counts as a failure of the GPU.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuFaultSummary {
    pub fault_count: Number,
    /// The app stopped drawing on the GPU, and no kill just before it says why.
    pub unexplained_fallback: bool,
    pub last_fault_at: Option<String>,
    /// The one a report names.
    pub last_fault_death: Option<GpuDeathRecord>,
}

/// `summarizeGpuFaults(record)`
#[must_use]
pub fn summarize_gpu_faults(record: &GpuEscalationRecord) -> GpuFaultSummary {
    let (faults, others): (Vec<_>, Vec<_>) = record
        .deaths
        .iter()
        .partition(|death| is_gpu_fault_death(death));
    let mut fault_count: Number = faults.len().into();
    let mut times: Vec<i64> = faults
        .iter()
        .filter_map(|death| time_of(&death.at))
        .collect();
    // A record from before `deaths` existed has only its count.
    if record.deaths.is_empty() && record.count > 0.0 {
        fault_count = record.count;
        times.extend(time_of(&record.last_at));
    }
    let explains = |change_at: i64| {
        let mut deaths = others.iter().filter_map(|death| time_of(&death.at));
        deaths
            .any(|death_at| (0..=FALLBACK_EXPLAINED_BY_DEATH_MS).contains(&(change_at - death_at)))
    };
    let changes = record
        .mode_changes
        .iter()
        .filter_map(|change| time_of(&change.at));
    let unexplained: Vec<i64> = changes.filter(|change_at| !explains(*change_at)).collect();
    let last_fault_at = times.iter().chain(&unexplained).max();
    GpuFaultSummary {
        fault_count,
        unexplained_fallback: !unexplained.is_empty(),
        last_fault_at: last_fault_at.map(|time| iso_string(*time)),
        last_fault_death: faults.last().map(|death| (*death).clone()),
    }
}

/// How the previous run ended.
#[derive(Debug, Clone, Copy, Default)]
pub struct EscalationReportContext<'a> {
    /// `clean`, `failsafe` or `abrupt`.
    pub previous_run_exit: Option<&'a str>,
    /// Its last sign of life.
    pub last_known_alive_at: Option<&'a str>,
}

/// `gpuEndedPreviousRun(record, context)`: whether the previous run died of its GPU. This is what turns
/// drawing on the GPU off, so all of it has to hold: the run ended with no word, the GPU failed again and
/// again, and the last failure was near the end.
#[must_use]
pub fn gpu_ended_previous_run(
    record: &GpuEscalationRecord,
    context: EscalationReportContext<'_>,
) -> bool {
    let faults = summarize_gpu_faults(record);
    let is_loop = faults.fault_count >= f64::from(MAX_CRASHES) || faults.unexplained_fallback;
    let last_fault = faults.last_fault_at.as_deref().and_then(time_of);
    let last_alive = context.last_known_alive_at.and_then(time_of);
    context.previous_run_exit == Some("abrupt")
        && is_loop
        && (last_fault.zip(last_alive))
            .is_some_and(|(fault, alive)| fault >= alive - DEATH_NEAR_RUN_END_MS)
}

/// `shouldReportEscalation(record, context)`: whether the record is worth a report. A crash loop the app got
/// over is, though the user saw nothing. A single step down on a run that went on is not.
#[must_use]
pub fn should_report_escalation(
    record: &GpuEscalationRecord,
    context: EscalationReportContext<'_>,
) -> bool {
    summarize_gpu_faults(record).fault_count >= f64::from(MAX_CRASHES)
        || gpu_ended_previous_run(record, context)
}

/// What a report says beside the record, read on the start that sends it.
#[derive(Debug, Clone)]
pub struct GpuReportFacts {
    pub feature_status_on_report: FeatureStatus,
    pub previous_run_exit: Value,
    /// `app.getGPUInfo('complete')`, or null when it failed.
    pub gpu_info_on_report: Value,
    pub killed_the_last_run: bool,
    pub software_rendering_engaged: bool,
}

/// A number of a graphics card, in the hexadecimal form every table of them has.
fn pci_id(value: Option<&Value>) -> String {
    let Some(id) = value.and_then(Value::as_f64) else {
        return unknown();
    };
    // These are whole numbers. JavaScript would write a fraction in base 16 as well.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a card's number has 16 bits"
    )]
    let id = id as i64;
    let digits = format!("{}{:x}", if id < 0 { "-" } else { "" }, id.unsigned_abs());
    format!("0x{digits:0>4}")
}

fn describe_gpu_device(device: &Value) -> String {
    let mut parts = vec![
        format!("vendor={}", pci_id(device.get("vendorId"))),
        format!("device={}", pci_id(device.get("deviceId"))),
    ];
    let version = text(device, "driverVersion").map(|version| format!("driver={version}"));
    let vendor = text(device, "driverVendor").map(|vendor| format!("driverVendor={vendor}"));
    let active = device.get("active") == Some(&Value::Bool(true));
    parts.extend(
        version
            .into_iter()
            .chain(vendor)
            .chain(active.then(|| "active".to_owned())),
    );
    parts.join(" ")
}

fn or_word(number: Option<Number>, word: &str) -> String {
    number.map_or_else(|| word.to_owned(), |number| number.to_string())
}

fn describe_gpu_death(death: &GpuDeathRecord) -> String {
    format!(
        "{} code={} at={} compositing={} webgl={}{}",
        death.reason,
        or_word(death.exit_code, "none"),
        death.at,
        death.compositing,
        death.webgl,
        if death.quit_begun { " quit=begun" } else { "" },
    )
}

fn describe_gpu_mode_change(change: &GpuModeChangeRecord) -> String {
    let line = format!(
        "at={} compositing={} webgl={}",
        change.at, change.compositing, change.webgl
    );
    let Some(linux) = &change.linux else {
        return line;
    };
    format!(
        "{line} zygote={} schedulingEntities={} maxUserProcesses={}",
        linux.zygote.as_str(),
        or_word(linux.scheduling_entities, "unknown"),
        linux.max_user_processes.as_deref().unwrap_or("unknown"),
    )
}

/// `buildGpuProcessContext(record, facts)`: what a report carries under `gpu_process`. A list has one line of
/// text per entry, because a report is cut off three levels down.
#[must_use]
pub fn build_gpu_process_context(record: &GpuEscalationRecord, facts: &GpuReportFacts) -> Value {
    json!({
        "reason": record.reason,
        "exitCode": record.exit_code,
        "count": record.count,
        "faultDeathCount": summarize_gpu_faults(record).fault_count,
        "firstAt": record.first_at,
        "lastAt": record.last_at,
        "escalatedInVersion": record.app_version,
        "featureStatusAtEscalation": record.feature_status,
        "featureStatusOnReport": facts.feature_status_on_report,
        "previousRunExit": facts.previous_run_exit,
        "deaths": record.deaths.iter().map(describe_gpu_death).collect::<Vec<_>>(),
        "modeChanges": record.mode_changes.iter().map(describe_gpu_mode_change).collect::<Vec<_>>(),
        "gpuInfoOnReport": summarize_gpu_info(&facts.gpu_info_on_report),
        "killedTheLastRun": facts.killed_the_last_run,
        "softwareRenderingEngaged": facts.software_rendering_engaged,
    })
}

/// `summarizeGpuInfo(info)`: the few parts of the engine's 7 KB about the graphics card that a person would
/// read.
#[must_use]
pub fn summarize_gpu_info(info: &Value) -> Option<Map<String, Value>> {
    if !info.is_object() && !info.is_array() {
        return None;
    }
    let attributes = info.get("auxAttributes").unwrap_or(&Value::Null);
    let devices = list(info, "gpuDevice")
        .iter()
        .take(4)
        .map(describe_gpu_device);
    let devices = devices.collect::<Vec<_>>().join("; ");
    let mut summary = Map::from_iter([("gpuDevice".to_owned(), Value::from(devices))]);
    let parts = [
        (info, "machineModelName"),
        (info, "machineModelVersion"),
        (attributes, "glRenderer"),
        (attributes, "glVendor"),
        (attributes, "glVersion"),
        (attributes, "isSoftwareRendering"),
    ];
    for (from, name) in parts {
        summary.extend(from.get(name).map(|value| (name.to_owned(), value.clone())));
    }
    Some(summary)
}
