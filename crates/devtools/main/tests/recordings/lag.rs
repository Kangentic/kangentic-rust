//! The lag journal, its reader and what is judged from them.

use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_browser_cdp::{CommandError, PageDriver};
use kangentic_devtools::MainPage;
use kangentic_devtools::lag::budget::{JudgedReport, evaluate_diagnostics_budget};
use kangentic_devtools::lag::cpu_profile::{CpuProfile, CpuProfiles, ProfileError, RunningProfile};
use kangentic_devtools::lag::host::{
    LagJournalHost, LagJournalHostParts, StartupTimeline, StartupTimelineSink,
};
use kangentic_devtools::lag::journal::{
    LagJournal, LagJournalLaunchFacts, LagJournalOptions, RendererLagRecords, StartupMark,
    lag_journal_directory, launch_id_of,
};
use kangentic_devtools::lag::reader::{KEEP_LAUNCHES, LagJournalReport, LagJournals, ReadLaunch};
use kangentic_devtools::lag::stall_profiler::{
    StallProfileSummary, StallProfiler, StallProfilerParts, stall_profile_directory,
};
use kangentic_devtools::server::app::InspectedApp;
use kangentic_diagnostics::clock::MeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::{
    DelayWindow, EventLoopLagSpike, LagMonitor, LagRecord, SlowSyncWork,
};
use kangentic_diagnostics::logs::append_queue::{AppendFiles, AppendQueue};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::time::sleep;

use crate::fakes::{FakePage, Log, attached_driver};
use crate::load;
use crate::memory::MemoryFiles;
use crate::server_scene::Stage;

/// 2026-11-24T04:00:00.000Z
const LAUNCH: i64 = 1_795_492_800_000;
const DIRECTORY: &str = "/config/logs/lag";

#[derive(Default)]
struct HandClock(AtomicI64);

impl Clock for HandClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

impl MeasuringClock for HandClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }

    /// Since the launch.
    fn elapsed_ms(&self) -> f64 {
        f64::from(i32::try_from((self.0.load(Ordering::SeqCst) - LAUNCH).max(0)).unwrap())
    }
}

impl HandClock {
    fn stall(&self, milliseconds: i64) {
        self.0.fetch_add(milliseconds, Ordering::SeqCst);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rings {
    recent_spikes: Vec<EventLoopLagSpike>,
    recent_slow_sync_work: Vec<SlowSyncWork>,
    recent_relayed_slow_sync_work: Vec<SlowSyncWork>,
    recent_delay_windows: Vec<DelayWindow>,
}

/// One call of the journal. One member besides `now` is there, and `from` with `lag`.
#[derive(Deserialize)]
struct Step {
    now: i64,
    launch: Option<LagJournalLaunchFacts>,
    backfill: Option<Rings>,
    lag: Option<LagRecord>,
    from: Option<String>,
    stall: Option<StallProfileSummary>,
    startup: Option<Vec<StartupMark>>,
    renderer: Option<RendererLagRecords>,
    exit: Option<String>,
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_the_journal_as_the_original_does() {
    for case in load("write-journal") {
        let files = Arc::new(MemoryFiles::new(case.files()));
        let clock = Arc::new(HandClock::default());
        let monitor = Arc::new(LagMonitor::new(
            Arc::clone(&clock) as Arc<dyn MeasuringClock>
        ));
        let queue = AppendQueue::new(
            Arc::clone(&files) as Arc<dyn AppendFiles>,
            Handle::current(),
        );
        let mut options =
            LagJournalOptions::new(DIRECTORY.to_owned(), Platform::Linux, LAUNCH, 4242);
        if let Some(limit) = case.argument(0) {
            options.launch_window_ms = 10_000;
            options.max_run_file_bytes = limit;
        }
        let journal = LagJournal::new(
            options,
            queue.clone(),
            Arc::clone(&monitor),
            Arc::clone(&clock) as Arc<dyn Clock>,
        );
        for step in case.argument::<Vec<Step>>(1) {
            clock.0.store(LAUNCH + step.now, Ordering::SeqCst);
            if let Some(facts) = step.launch {
                journal.record_launch(&facts);
            }
            if let Some(rings) = step.backfill {
                let mut report = monitor.report();
                report.recent_spikes = rings.recent_spikes;
                report.recent_slow_sync_work = rings.recent_slow_sync_work;
                report.recent_relayed_slow_sync_work = rings.recent_relayed_slow_sync_work;
                report.recent_delay_windows = rings.recent_delay_windows;
                journal.backfill(&report);
            }
            if let Some(record) = step.lag {
                journal.record_lag(&record, step.from.as_deref());
            }
            if let Some(summary) = step.stall {
                journal.record_stall(&summary);
            }
            if let Some(marks) = step.startup {
                journal.record_startup(&marks);
            }
            if let Some(records) = step.renderer {
                journal.record_renderer(&records);
            }
            if let Some(reason) = step.exit {
                journal.record_exit(&reason);
            }
            queue.wait_until_written();
        }
        case.assert_returns(&journal.launch_id());
        case.assert_files(&files.left());
    }
}

#[test]
fn names_launches_and_their_folder() {
    for case in load("launch-id-of") {
        case.assert_returns(&launch_id_of(case.argument(0), case.argument(1)));
    }
    for case in load("lag-journal-directory") {
        let directory = lag_journal_directory(&case.argument::<String>(0), Platform::Windows);
        case.assert_returns(&directory);
    }
}

fn journals(files: &Arc<MemoryFiles>, directory: &str) -> LagJournals {
    LagJournals {
        files: Arc::clone(files) as Arc<dyn Files>,
        platform: Platform::Linux,
        directory: directory.to_owned(),
    }
}

#[test]
fn takes_a_line_for_whole_when_the_original_does() {
    for case in load("is-journal-line") {
        let file = format!("{DIRECTORY}/id.jsonl");
        let disk = BTreeMap::from([(file, case.argument::<String>(0))]);
        let journals = journals(&Arc::new(MemoryFiles::new(&disk)), DIRECTORY);
        let report = journals.read("id", &ReadLaunch::default()).unwrap();
        case.assert_returns(&(report.unreadable_lines == 0));
    }
}

#[test]
fn lists_finds_and_prunes_launches() {
    for case in load("list-launches") {
        let files = Arc::new(MemoryFiles::new(case.files()));
        let journals = journals(&files, &case.argument::<String>(0));
        let current: Option<String> = case.argument(1);
        case.assert_returns(&journals.list(current.as_deref()).unwrap());
    }
    for case in load("resolve-launch-id") {
        let files = Arc::new(MemoryFiles::new(case.files()));
        let journals = journals(&files, &case.argument::<String>(0));
        let current: Option<String> = case.argument(2);
        let launch = journals.resolve(&case.argument::<String>(1), current.as_deref());
        case.assert_returns(&launch.unwrap());
    }
    for case in load("prune-launches") {
        let files = Arc::new(MemoryFiles::new(case.files()));
        let journals = journals(&files, &case.argument::<String>(0));
        let keep = case.raw_argument(1).map(|_| case.argument(1));
        case.assert_returns(&journals.prune(keep.unwrap_or(KEEP_LAUNCHES)).unwrap());
        case.assert_files(&files.left());
    }
}

#[test]
fn a_launch_was_last_written_when_its_newest_file_was() {
    let id = "2026-11-24T04-00-00-000Z-1";
    let path = |suffix: &str| format!("{DIRECTORY}/{id}{suffix}");
    let all = [".launch.jsonl", ".jsonl", ".jsonl.1"].map(|suffix| (path(suffix), String::new()));
    let files = Arc::new(MemoryFiles::new(&all.into()));
    files.touch(&path(".jsonl"), 1_795_492_805_250_999_999);
    let launches = journals(&files, DIRECTORY).list(None).unwrap();
    assert_eq!(launches[0].last_write_at, "2026-11-24T04:00:05.250Z");
}

#[test]
fn leaves_a_launch_whose_file_is_open_out_of_what_it_removed() {
    let names = ["2026-11-24T04-00-00-000Z-1", "2026-11-24T04-01-00-000Z-2"];
    let file = |id: &str| (format!("{DIRECTORY}/{id}.launch.jsonl"), String::new());
    let files = Arc::new(MemoryFiles::new(&names.map(file).into()));
    files.hold(&file(names[0]).0);
    assert_eq!(journals(&files, DIRECTORY).prune(0).unwrap(), [names[1]]);
    assert_eq!(files.left().len(), 1);
}

fn at(second: u32) -> String {
    format!("2026-11-24T04:00:{second:02}.000Z")
}

fn spike_line(second: u32, lag_ms: u32) -> String {
    json!({ "type": "spike", "at": at(second), "process": "main", "lagMs": lag_ms }).to_string()
}

fn read(files: &[(&str, String)], options: &ReadLaunch) -> LagJournalReport {
    let path = |(suffix, text): &(&str, String)| (format!("{DIRECTORY}/id{suffix}"), text.clone());
    let files = Arc::new(MemoryFiles::new(&files.iter().map(path).collect()));
    journals(&files, DIRECTORY).read("id", options).unwrap()
}

/// The cases of `tests/unit/lag-journal.test.ts` that read a file, which the recorder cannot open.
#[test]
fn reads_a_launch_back() {
    let stall = json!({ "detectedAt": at(9), "maxDelayMs": 143, "from": "a newer build" });
    let frame = json!({ "at": at(5), "durationMs": 180 });
    let launch = json!({ "type": "launch", "at": at(0), "launchId": "id", "versions": {}, "platform": "win32" });
    let window = json!({ "type": "window", "at": at(10), "process": "main", "maxMs": 69.5, "p99Ms": 16.3, "meanMs": 7.2, "note": "stall-profiler" });
    let quiet = json!({ "type": "window", "at": at(10), "maxMs": 17, "p99Ms": 16, "meanMs": 7, "note": "" });
    let first = [
        launch.to_string(),
        json!({ "type": "startup", "at": at(1), "marks": [{ "label": "ready", "elapsedMs": 3850 }] })
            .to_string(),
        String::new(),
        spike_line(4, 95),
        json!({ "type": "span", "at": at(3), "process": "main", "label": "db", "ms": 64, "more": 1 })
            .to_string(),
        window.to_string(),
        quiet.to_string(),
        json!({ "type": "stall", "at": at(9), "process": "main", "summary": stall }).to_string(),
        json!({ "type": "long-frame", "at": at(5), "process": "renderer", "frame": frame }).to_string(),
        json!({ "type": "future-kind", "at": at(2) }).to_string(),
        json!({ "type": "spike", "process": "main", "lagMs": 80 }).to_string(),
        json!({ "type": "exit", "at": at(30), "reason": "quit", "more": 1 }).to_string(),
        r#"{"type":"spike","at":"2026-11-24T04:00:0"#.to_owned(),
    ];
    let report = read(
        &[(".launch.jsonl", first.join("\r\n"))],
        &ReadLaunch::default(),
    );
    let mut noted = window.clone();
    noted.as_object_mut().unwrap().remove("type");
    assert_eq!(
        serde_json::to_value(&report).unwrap(),
        json!({
            "launchId": "id",
            "launch": launch,
            "startup": [{ "label": "ready", "elapsedMs": 3850 }],
            "exit": { "at": at(30), "reason": "quit" },
            "firstRecordAt": at(2),
            "lastRecordAt": at(10),
            "counts": { "spike": 1, "span": 1, "window": 2, "stall": 1, "long-frame": 1, "future-kind": 1 },
            "unreadableLines": 2,
            "truncated": false,
            "stalls": [stall],
            "spikes": [{ "at": at(4), "process": "main", "lagMs": 95 }],
            "spans": [{ "at": at(3), "process": "main", "label": "db", "ms": 64 }],
            "windows": [noted, { "at": at(10), "maxMs": 17, "p99Ms": 16, "meanMs": 7 }],
            "longFrames": [frame],
        })
    );

    let lags = |report: &LagJournalReport| -> Vec<Value> {
        report
            .spikes
            .iter()
            .map(|spike| spike["lagMs"].clone())
            .collect()
    };
    let files = [
        (".jsonl", spike_line(3, 300)),
        (".jsonl.1", spike_line(2, 200)),
        (".launch.jsonl", spike_line(1, 100)),
    ];
    assert_eq!(lags(&read(&files, &ReadLaunch::default())), [100, 200, 300]);

    let spikes: Vec<String> = (1..=6)
        .map(|second| spike_line(second, 80 + second))
        .collect();
    let files = [(".launch.jsonl", spikes.join("\n"))];
    let ranged = ReadLaunch {
        since: Some(at(2)),
        until: Some(at(5)),
        max_records: None,
    };
    let ranged = read(&files, &ranged);
    assert_eq!(lags(&ranged), [82, 83, 84, 85]);
    assert_eq!(ranged.counts["spike"], 4);
    let open = ReadLaunch {
        until: Some(String::new()),
        ..ReadLaunch::default()
    };
    assert_eq!(lags(&read(&files, &open)).len(), 6);
    let capped = ReadLaunch {
        since: Some(String::new()),
        until: None,
        max_records: Some(2),
    };
    let capped = read(&files, &capped);
    assert_eq!(lags(&capped), [85, 86]);
    assert_eq!((capped.counts["spike"], capped.truncated), (6, true));

    // How the launch started and ended is kept whatever is asked, and 500 of the rest without a number.
    let mut lines: Vec<String> = (0..501).map(|lag_ms| spike_line(1, lag_ms)).collect();
    lines.extend(first[..2].iter().cloned());
    lines.push(first[11].clone());
    let files = [(".launch.jsonl", lines.join("\n"))];
    let all = read(&files, &ReadLaunch::default());
    assert_eq!((all.spikes.len(), all.truncated), (500, true));
    assert_eq!(all.spikes[0]["lagMs"], 1);
    let late = ReadLaunch {
        since: Some("2027".to_owned()),
        ..ReadLaunch::default()
    };
    let late = read(&files, &late);
    assert!(late.launch.is_some() && late.startup.is_some() && late.exit.is_some());
    assert_eq!((late.spikes.len(), late.first_record_at), (0, None));
}

#[test]
fn summarizes_profiles() {
    for case in load("summarize-profile") {
        case.assert_returns(&case.argument::<CpuProfile>(0).summarize(case.argument(1)));
    }
    for case in load("summarize-busy-profile") {
        case.assert_returns(
            &case
                .argument::<CpuProfile>(0)
                .summarize_busy(case.argument(1)),
        );
    }
}

/// The cases of `tests/unit/stall-profiler.test.ts` that read a profile V8 wrote.
#[test]
fn summarizes_a_real_profile() {
    let path = "../../../tests/fixtures/v8-cpu-profile-node-24.15.0.cpuprofile";
    let mut profile: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let summary = CpuProfile::deserialize(&profile).unwrap().summarize(None);
    assert_eq!(summary.longest_busy_run_ms.unwrap(), 69.4);
    let names: Vec<&str> = summary
        .top_frames
        .iter()
        .map(|frame| &*frame.function_name)
        .collect();
    assert!(names.contains(&"burn"));
    for unblamed in ["startCpuProfile", "(idle)", "(root)"] {
        assert!(!names.contains(&unblamed));
    }
    let place = |name: &str| {
        let is_it = |line: &String| line.split(' ').next() == Some(name);
        summary.heaviest_stack.iter().position(is_it).unwrap()
    };
    assert!(place("dispatch") < place("parseTranscript"));
    assert!(place("parseTranscript") < place("burn"));

    for list in ["samples", "timeDeltas"] {
        profile[list].as_array_mut().unwrap().truncate(27);
    }
    let summary = CpuProfile::deserialize(&profile).unwrap().summarize(None);
    assert_eq!(summary.longest_busy_run_ms.unwrap(), 53.0);
    assert!(summary.top_frames.is_empty() && summary.heaviest_stack.is_empty());
}

#[test]
fn judges_what_the_developer_tools_cost() {
    for case in load("evaluate-diagnostics-budget") {
        let stalls: Vec<StallProfileSummary> = case.argument(1);
        case.assert_returns(&evaluate_diagnostics_budget(
            &case.argument::<JudgedReport>(0),
            &stalls,
        ));
    }
    let monitor = LagMonitor::new(Arc::new(HandClock::default()));
    monitor.relay_slow_sync_spans(Some(Arc::new(|_, _| ())));
    monitor.record_sync_span("diag:ipc-record", 40.0);
    let judged = JudgedReport::from(&monitor.report());
    assert_eq!(
        judged.sync_work_by_label["diag:ipc-record"].at_least_ms["32"],
        1
    );
    assert!(!evaluate_diagnostics_budget(&judged, &[]).pass);
}

#[derive(Default)]
struct Timeline(Mutex<Option<StartupTimelineSink>>);

impl StartupTimeline for Timeline {
    fn set_sink(&self, sink: Option<StartupTimelineSink>) {
        *self.0.lock().unwrap() = sink;
    }
}

impl Timeline {
    fn finish(&self) {
        let sink = self.0.lock().unwrap().clone();
        let mark = json!({ "label": "window_ready", "elapsedMs": 12 });
        if let Some(sink) = sink {
            sink(&[serde_json::from_value(mark).unwrap()]);
        }
    }
}

fn facts() -> LagJournalLaunchFacts {
    let facts = json!({
        "versions": {}, "platform": "win32", "arch": "x64", "ephemeralPreview": false, "diagnostics": {},
    });
    serde_json::from_value(facts).unwrap()
}

/// The host with everything around it, as `tests/unit/lag-journal-host.test.ts` sets it up.
struct Hosted {
    host: LagJournalHost,
    profiler: Arc<StallProfiler>,
    clock: Arc<HandClock>,
    monitor: Arc<LagMonitor>,
    timeline: Arc<Timeline>,
    files: Arc<MemoryFiles>,
    queue: AppendQueue,
}

impl Hosted {
    fn start(page: MainPage, files: &BTreeMap<String, String>) -> Self {
        let files = Arc::new(MemoryFiles::new(files));
        let clock = Arc::new(HandClock(AtomicI64::new(LAUNCH)));
        let monitor = Arc::new(LagMonitor::new(
            Arc::clone(&clock) as Arc<dyn MeasuringClock>
        ));
        // Spans are only kept while they are counted: a relay stands in for the monitor's timers.
        monitor.relay_slow_sync_spans(Some(Arc::new(|_, _| ())));
        let queue = AppendQueue::new(
            Arc::clone(&files) as Arc<dyn AppendFiles>,
            Handle::current(),
        );
        let timeline = Arc::new(Timeline::default());
        let profiler = Arc::new(StallProfiler::new(StallProfilerParts {
            profiles: None,
            monitor: Arc::clone(&monitor),
            clock: Arc::clone(&clock) as Arc<dyn MeasuringClock>,
            files: Arc::clone(&files) as Arc<dyn Files>,
            platform: Platform::Linux,
            directory: "/config/stall-profiles".to_owned(),
        }));
        let host = LagJournalHost::new(LagJournalHostParts {
            monitor: Arc::clone(&monitor),
            stall_profiler: Arc::clone(&profiler),
            startup: Arc::clone(&timeline) as Arc<dyn StartupTimeline>,
            page,
            queue: queue.clone(),
            files: Arc::clone(&files) as Arc<dyn Files>,
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
        });
        let options = LagJournalOptions::new(DIRECTORY.to_owned(), Platform::Linux, LAUNCH, 4242);
        host.start(options, &facts());
        Self {
            host,
            profiler,
            clock,
            monitor,
            timeline,
            files,
            queue,
        }
    }

    fn read(&self) -> LagJournalReport {
        self.queue.wait_until_written();
        let journals = journals(&self.files, DIRECTORY);
        let id = launch_id_of(LAUNCH, 4242);
        journals.read(&id, &ReadLaunch::default()).unwrap()
    }

    fn record_everything(&self) {
        self.monitor.record_sync_span("db:transaction", 40.0);
        let spike = json!({ "kind": "spike", "at": at(5), "lagMs": 95 });
        let spike: LagRecord = serde_json::from_value(spike).unwrap();
        self.monitor.relay_record("pty-host", &spike);
        self.timeline.finish();
    }
}

#[tokio::test(start_paused = true)]
async fn the_host_writes_what_the_app_says_until_it_stops() {
    let hosted = Hosted::start(Arc::new(|| None), &BTreeMap::new());
    let (_, id) = hosted.host.location().unwrap();
    assert_eq!(id, "2026-11-24T04-00-00-000Z-4242");
    hosted.record_everything();
    let report = hosted.read();
    assert_eq!(report.launch.unwrap()["platform"], "win32");
    assert_eq!(report.spans[0]["label"], "db:transaction");
    assert_eq!(
        report.spikes,
        [json!({ "at": at(5), "process": "pty-host", "lagMs": 95 })]
    );
    assert_eq!(report.startup.unwrap()[0]["label"], "window_ready");

    hosted.host.stop("quit");
    let at_exit = hosted.read();
    assert_eq!(at_exit.exit.as_ref().unwrap()["reason"], "quit");
    assert!(hosted.host.location().is_none());
    hosted.record_everything();
    hosted.host.stop("again");
    assert_eq!(hosted.read(), at_exit);
}

/// What the page answers with, after what the journal then holds.
async fn collected(
    attached: bool,
    answer: Result<Value, CommandError>,
) -> (LagJournalReport, usize) {
    let page = Arc::new(FakePage::new(move |method, _| match method {
        "Runtime.evaluate" => answer.clone(),
        _ => Ok(json!({})),
    }));
    let driver: PageDriver = attached_driver(&page);
    if !attached {
        driver.detach();
    }
    let hosted = Hosted::start(Arc::new(move || Some(driver.clone())), &BTreeMap::new());
    sleep(Duration::from_millis(30_500)).await;
    let asked = page.sent("Runtime.evaluate");
    if let Some(asked) = asked.first() {
        let expression = asked["expression"].as_str().unwrap();
        assert!(expression.contains("window.__kangenticTakeLagRecords"));
    }
    let report = hosted.read();
    hosted.host.stop("test-end");
    (report, asked.len())
}

#[tokio::test(start_paused = true)]
async fn the_host_collects_what_the_window_recorded() {
    let frame = json!({
        "at": at(18), "durationMs": 180, "blockingMs": 130, "renderMs": 12, "styleLayoutMs": 9, "scripts": [],
    });
    let records = json!({ "spikes": [{ "at": at(19), "lagMs": 120 }], "longFrames": [frame] });
    let value = |value: Value| Ok(json!({ "result": { "value": value } }));
    let (report, asked) = collected(true, value(records.clone())).await;
    assert_eq!(asked, 1);
    assert_eq!(
        report.spikes,
        [json!({ "at": at(19), "process": "renderer", "lagMs": 120 })]
    );
    assert_eq!(report.long_frames, [frame]);

    let threw =
        json!({ "result": { "value": records }, "exceptionDetails": { "text": "Uncaught" } });
    for (attached, answer, times) in [
        (false, value(Value::Null), 0),
        (true, Ok(threw), 1),
        (true, Err(CommandError::new("debugger detached")), 1),
        (true, value(Value::Null), 1),
        (true, value(json!({ "spikes": "x", "longFrames": [] })), 1),
    ] {
        let (report, asked) = collected(attached, answer).await;
        assert_eq!(asked, times);
        assert_eq!((report.spikes, report.long_frames), (vec![], vec![]));
    }
}

/// The first time, the page never answers.
#[tokio::test(start_paused = true)]
async fn the_host_asks_the_window_again_whatever_became_of_the_last_time() {
    let records = |lag_ms: u32| {
        let records = json!({ "spikes": [{ "at": at(19), "lagMs": lag_ms }], "longFrames": [] });
        json!({ "result": { "value": records } })
    };
    let stage = Stage::of(json!({ "rules": [
        { "on": "Runtime.evaluate", "never": true, "times": 1 },
        { "on": "Runtime.evaluate", "value": records(120), "times": 1 },
        { "on": "Runtime.evaluate", "value": records(130), "afterMs": 2_000 },
    ] }))
    .await;
    let driver = stage.app.main_window().unwrap().page;
    let hosted = Hosted::start(Arc::new(move || Some(driver.clone())), &BTreeMap::new());
    let lags = || -> Vec<Value> {
        let spikes = hosted.read().spikes.into_iter();
        spikes.map(|spike| spike["lagMs"].clone()).collect()
    };
    sleep(Duration::from_millis(60_500)).await;
    assert_eq!(lags(), [120]);
    // What the page still works on when the journal stops is written down.
    sleep(Duration::from_secs(30)).await;
    hosted.host.stop("quit");
    sleep(Duration::from_secs(60)).await;
    assert_eq!(lags(), [120, 130]);
    assert_eq!(stage.page.sent("Runtime.evaluate").len(), 3);
}

#[tokio::test(start_paused = true)]
async fn the_host_starts_once_with_what_was_there_before() {
    let hosted = Hosted::start(Arc::new(|| None), &BTreeMap::new());
    hosted.monitor.record_sync_span("db:open", 40.0);
    let start = || {
        let options = LagJournalOptions::new(DIRECTORY.to_owned(), Platform::Linux, LAUNCH + 1, 5);
        hosted.host.start(options, &facts());
    };
    start();
    assert_eq!(
        hosted.host.location().unwrap().1,
        launch_id_of(LAUNCH, 4242)
    );

    hosted.host.stop("quit");
    start();
    hosted.queue.wait_until_written();
    let journals = journals(&hosted.files, DIRECTORY);
    let report = journals.read(&launch_id_of(LAUNCH + 1, 5), &ReadLaunch::default());
    assert_eq!(report.unwrap().spans[0]["label"], "db:open");
}

/// Without a CPU profiler, which is how the app runs it.
#[tokio::test(start_paused = true)]
async fn the_host_writes_down_a_stall() {
    let hosted = Hosted::start(Arc::new(|| None), &BTreeMap::new());
    hosted.profiler.start();
    sleep(Duration::from_millis(1_500)).await;
    hosted.clock.stall(200);
    sleep(Duration::from_secs(2)).await;
    while hosted.read().stalls.is_empty() {
        tokio::task::yield_now().await;
    }
    hosted.profiler.stop();
    let stalls = hosted.read().stalls;
    assert_eq!((stalls.len(), &stalls[0]["maxDelayMs"]), (1, &json!(200)));
}

#[tokio::test(start_paused = true)]
async fn the_host_prunes_old_launches_after_a_minute() {
    let old = |index: i64| {
        let id = launch_id_of(1_577_836_800_000 + index * 60_000, 1_000);
        (format!("{DIRECTORY}/{id}.launch.jsonl"), String::new())
    };
    let olds: BTreeMap<String, String> = (0..33).map(old).collect();
    let hosted = Hosted::start(Arc::new(|| None), &olds);
    hosted.queue.wait_until_written();
    assert_eq!(hosted.files.left().len(), 34);
    sleep(Duration::from_secs(61)).await;
    let left = hosted.files.left();
    assert_eq!(left.len(), KEEP_LAUNCHES);
    assert!(!left.contains_key(&old(3).0) && left.contains_key(&old(4).0));

    let hosted = Hosted::start(Arc::new(|| None), &olds);
    hosted.host.stop("quit");
    sleep(Duration::from_secs(120)).await;
    hosted.queue.wait_until_written();
    assert_eq!(hosted.files.left().len(), 34);
}

/// A clock on which each look takes longer than a frame.
#[derive(Default)]
struct SlowClock(AtomicI64);

impl MeasuringClock for SlowClock {
    fn now_ms(&self) -> i64 {
        LAUNCH
    }

    fn elapsed_ms(&self) -> f64 {
        let looks = self.0.fetch_add(1, Ordering::SeqCst);
        f64::from(i32::try_from(looks).unwrap()) * 100.0
    }
}

/// Writing a line is timed too. A slow write reports itself to the journal, which has to drop that report or
/// it would write without an end.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_write_of_the_journal_writes_nothing_about_itself() {
    let files = Arc::new(MemoryFiles::new(&BTreeMap::new()));
    let clock = Arc::new(SlowClock::default());
    let monitor = Arc::new(LagMonitor::new(clock as Arc<dyn MeasuringClock>));
    monitor.relay_slow_sync_spans(Some(Arc::new(|_, _| ())));
    let queue = AppendQueue::new(
        Arc::clone(&files) as Arc<dyn AppendFiles>,
        Handle::current(),
    );
    let options = LagJournalOptions::new(DIRECTORY.to_owned(), Platform::Linux, LAUNCH, 4242);
    let now = Arc::new(HandClock(AtomicI64::new(LAUNCH)));
    let journal = Arc::new(LagJournal::new(
        options,
        queue.clone(),
        Arc::clone(&monitor),
        now as Arc<dyn Clock>,
    ));
    let target = Arc::clone(&journal);
    monitor.set_record_sink(Some(Arc::new(move |record, from| {
        target.record_lag(record, from);
        Ok(())
    })));
    journal.record_exit("quit");
    queue.wait_until_written();
    monitor.set_record_sink(None);
    let report = journals(&files, DIRECTORY)
        .read(&launch_id_of(LAUNCH, 4242), &ReadLaunch::default())
        .unwrap();
    assert_eq!(report.exit.unwrap()["reason"], "quit");
    assert!(report.spans.is_empty(), "{:?}", report.spans);
}

#[tokio::test(start_paused = true)]
async fn the_host_warns_of_records_it_cannot_read_and_of_launches_it_cannot_prune() {
    let log = Log::listen();
    let records = json!({ "spikes": [1], "longFrames": [] });
    let answer = Ok(json!({ "result": { "value": records } }));
    let (report, _) = collected(true, answer).await;
    assert!(report.spikes.is_empty());
    let warned = log.holding("[lag-journal] could not read the renderer records: ");
    assert_eq!(warned.len(), 1, "{warned:?}");

    // A file where the folder of the journals has to be.
    let files = BTreeMap::from([(DIRECTORY.to_owned(), String::new())]);
    let hosted = Hosted::start(Arc::new(|| None), &files);
    sleep(Duration::from_secs(61)).await;
    let pruned = "[lag-journal] could not prune old launches: ";
    for _ in 0..1_000 {
        if !log.holding(pruned).is_empty() {
            break;
        }
        sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(log.holding(pruned).len(), 1);
    hosted.host.stop("quit");
}

/// A file that cannot be looked at any more is left out of the list, and the others stay.
#[cfg(unix)]
#[test]
fn lists_the_launches_beside_a_file_that_is_gone() {
    let folder = tempfile::tempdir().unwrap();
    let kept = launch_id_of(LAUNCH, 1);
    let gone = launch_id_of(LAUNCH + 60_000, 2);
    fs::write(folder.path().join(format!("{kept}.launch.jsonl")), "").unwrap();
    let link = folder.path().join(format!("{gone}.launch.jsonl"));
    std::os::unix::fs::symlink(folder.path().join("nothing"), link).unwrap();
    let journals = LagJournals {
        files: Arc::new(kangentic_agent_common::files::SystemFiles),
        platform: Platform::current(),
        directory: folder.path().to_string_lossy().into_owned(),
    };
    let listed = journals.list(None).unwrap();
    let ids: Vec<_> = listed.into_iter().map(|launch| launch.id).collect();
    assert_eq!(ids, [kept]);
}

/// Profiles that cannot be started.
struct NoProfiler;

impl CpuProfiles for NoProfiler {
    fn start(&self) -> Result<Box<dyn RunningProfile>, ProfileError> {
        Err(ProfileError("profiler gone".to_owned()))
    }
}

#[test]
fn a_stall_profiler_that_cannot_start_says_so_and_stays_off() {
    let log = Log::listen();
    let clock = Arc::new(HandClock::default()) as Arc<dyn MeasuringClock>;
    let profiler = Arc::new(StallProfiler::new(StallProfilerParts {
        profiles: Some(Arc::new(NoProfiler)),
        monitor: Arc::new(LagMonitor::new(Arc::clone(&clock))),
        clock,
        files: Arc::new(MemoryFiles::new(&BTreeMap::new())),
        platform: Platform::Linux,
        directory: stall_profile_directory("/config", Platform::Linux),
    }));
    profiler.start();
    assert!(!profiler.is_running());
    let warned = log.holding("[stall-profiler] could not start: profiler gone");
    assert_eq!(warned.len(), 1, "{warned:?}");
}

#[test]
fn keeps_the_stall_profiles_in_a_folder_of_their_own() {
    assert_eq!(
        stall_profile_directory("/config", Platform::Linux),
        "/config/stall-profiles"
    );
}
