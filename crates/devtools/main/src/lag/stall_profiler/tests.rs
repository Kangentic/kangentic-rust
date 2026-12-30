//! The cases of `tests/unit/stall-profiler.test.ts` that drive the profiler with a clock and profiles of their
//! own.

use std::fs;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};

use kangentic_agent_common::files::SystemFiles;
use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;

const CHECK_MS: i64 = 1_000;

/// Both clocks, moved by hand.
struct HandClock {
    now_ms: AtomicI64,
    elapsed_ms: AtomicU32,
}

impl MeasuringClock for HandClock {
    fn now_ms(&self) -> i64 {
        self.now_ms.load(Ordering::SeqCst)
    }

    fn elapsed_ms(&self) -> f64 {
        self.elapsed_ms.load(Ordering::SeqCst).into()
    }
}

#[derive(Default)]
struct Counts {
    live: i32,
    live_after_stop: Vec<i32>,
    /// How often each profile was stopped, by the order they started in.
    stopped: Vec<u32>,
}

/// Profiles that take the time they are told to.
struct FakeProfiles {
    clock: Arc<HandClock>,
    counts: Arc<Mutex<Counts>>,
    text: String,
    cold_start_ms: u32,
    stop_ms: u32,
    start_fails_at: Option<usize>,
    stop_fails_for: Option<usize>,
}

struct FakeProfile {
    number: usize,
    stop_ms: u32,
    fails: bool,
    text: String,
    clock: Arc<HandClock>,
    counts: Arc<Mutex<Counts>>,
}

impl CpuProfiles for FakeProfiles {
    fn start(&self) -> Result<Box<dyn RunningProfile>, ProfileError> {
        let mut counts = lock(&self.counts);
        let number = counts.stopped.len();
        if self.start_fails_at == Some(number) {
            return Err(ProfileError("profiler gone".to_owned()));
        }
        if number == 0 {
            (self.clock.elapsed_ms).fetch_add(self.cold_start_ms, Ordering::SeqCst);
        }
        counts.live += 1;
        counts.stopped.push(0);
        Ok(Box::new(FakeProfile {
            number,
            stop_ms: self.stop_ms,
            fails: self.stop_fails_for == Some(number),
            text: self.text.clone(),
            clock: Arc::clone(&self.clock),
            counts: Arc::clone(&self.counts),
        }))
    }
}

impl RunningProfile for FakeProfile {
    fn stop(self: Box<Self>) -> Result<String, ProfileError> {
        self.clock
            .elapsed_ms
            .fetch_add(self.stop_ms, Ordering::SeqCst);
        let mut counts = lock(&self.counts);
        counts.live -= 1;
        let live = counts.live;
        counts.live_after_stop.push(live);
        counts.stopped[self.number] += 1;
        match self.fails {
            true => Err(ProfileError("already stopped".to_owned())),
            false => Ok(self.text.clone()),
        }
    }
}

/// Idle is 2, `dispatch` 3 and `parseTranscript` 4, which `dispatch` calls.
fn profile_of(samples: &[u64], delta_us: u32) -> Value {
    let frame = |name: &str, url: &str, line: i64| json!({ "functionName": name, "url": url, "lineNumber": line });
    json!({
        "nodes": [
            { "id": 1, "callFrame": frame("(root)", "", 0), "children": [2, 3] },
            { "id": 2, "callFrame": frame("(idle)", "", 0) },
            { "id": 3, "callFrame": frame("dispatch", "file:///app/main/ipc/router.js", 9), "children": [4] },
            { "id": 4, "callFrame": frame("parseTranscript", "file:///app/main/agent/transcript-parser.js", 41) },
        ],
        "samples": samples,
        "timeDeltas": vec![delta_us; samples.len()],
    })
}

struct Harness {
    profiler: Arc<StallProfiler>,
    clock: Arc<HandClock>,
    counts: Arc<Mutex<Counts>>,
    folder: TempDir,
    saves: Mutex<usize>,
}

#[derive(Clone)]
struct Options {
    text: String,
    cold_start_ms: u32,
    stop_ms: u32,
    start_fails_at: Option<usize>,
    stop_fails_for: Option<usize>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            text: profile_of(&[2, 4, 2], 1000).to_string(),
            cold_start_ms: 0,
            stop_ms: 0,
            start_fails_at: None,
            stop_fails_for: None,
        }
    }
}

impl Harness {
    fn new(options: Options) -> Self {
        let clock = Arc::new(HandClock {
            now_ms: AtomicI64::new(1_795_492_800_000),
            elapsed_ms: AtomicU32::new(0),
        });
        let counts = Arc::new(Mutex::new(Counts::default()));
        let monitor = Arc::new(LagMonitor::new(
            Arc::clone(&clock) as Arc<dyn MeasuringClock>
        ));
        // Spans are only kept while they are counted: a relay stands in for the monitor's timers.
        monitor.relay_slow_sync_spans(Some(Arc::new(|_, _| ())));
        let folder = tempfile::tempdir().unwrap();
        let profiler = StallProfiler::new(StallProfilerParts {
            profiles: Some(Arc::new(FakeProfiles {
                clock: Arc::clone(&clock),
                counts: Arc::clone(&counts),
                text: options.text,
                cold_start_ms: options.cold_start_ms,
                stop_ms: options.stop_ms,
                start_fails_at: options.start_fails_at,
                stop_fails_for: options.stop_fails_for,
            })),
            monitor,
            clock: Arc::clone(&clock) as Arc<dyn MeasuringClock>,
            files: Arc::new(SystemFiles),
            platform: Platform::current(),
            directory: folder
                .path()
                .join("profiles")
                .to_string_lossy()
                .into_owned(),
        });
        Self {
            profiler: Arc::new(profiler),
            clock,
            counts,
            folder,
            saves: Mutex::new(0),
        }
    }

    /// Started, and past the first check.
    fn started(options: Options) -> Self {
        let harness = Self::new(options);
        harness.profiler.begin().unwrap();
        harness.check(0.0);
        harness
    }

    fn check(&self, delay_ms: f64) {
        self.check_after(delay_ms, CHECK_MS);
    }

    /// One check, `since_last_ms` after the last, in a second whose longest delay was `delay_ms`.
    fn check_after(&self, delay_ms: f64, since_last_ms: i64) {
        self.clock.now_ms.fetch_add(since_last_ms, Ordering::SeqCst);
        {
            let mut delay = lock(&self.profiler.delay);
            delay.longest_ms = delay.longest_ms.max(delay_ms);
        }
        if let Some(save) = self.profiler.check() {
            *lock(&self.saves) += 1;
            self.profiler.finish(save);
        }
    }

    fn quiet_checks(&self, count: i64) {
        for _ in 0..count {
            self.check(0.0);
        }
    }

    fn saves(&self) -> usize {
        *lock(&self.saves)
    }

    fn spans(&self) -> Vec<(String, u64)> {
        let spans = self.profiler.parts.monitor.sync_work_by_label();
        spans
            .into_iter()
            .map(|(label, stats)| (label, stats.count))
            .collect()
    }
}

#[test]
fn never_stops_its_last_running_profile() {
    let harness = Harness::started(Options::default());
    for second in 1..=120 {
        harness.check(if second % 20 == 0 { 150.0 } else { 0.0 });
    }
    let counts = lock(&harness.counts);
    assert!(counts.live_after_stop.len() > 8);
    assert!(counts.live_after_stop.iter().all(|live| *live == 2));
    assert_eq!(counts.live, 2);
}

#[test]
fn saves_from_the_stall_line_on() {
    let harness = Harness::started(Options::default());
    harness.check(STALL_THRESHOLD_MS - 1.0);
    assert_eq!(harness.saves(), 0);
    harness.check(STALL_THRESHOLD_MS);
    assert_eq!(harness.saves(), 1);
}

#[test]
fn catches_a_stall_in_the_first_second_however_long_its_own_start_was() {
    let harness = Harness::new(Options {
        cold_start_ms: 200,
        ..Options::default()
    });
    harness.profiler.begin().unwrap();
    harness.check(124.0);
    assert_eq!(harness.saves(), 1);
    let spans = harness.profiler.parts.monitor.sync_work_by_label();
    assert_eq!(spans[START_LABEL].max_ms, 200.0);
}

#[test]
fn does_not_feed_on_its_own_save() {
    let harness = Harness::started(Options {
        stop_ms: 90,
        ..Options::default()
    });
    harness.check(120.0);
    assert_eq!(harness.saves(), 1);
    // The 90 ms of the save are in the next reading.
    harness.check(100.0);
    harness.quiet_checks(4);
    assert_eq!(harness.saves(), 1);
    harness.check(400.0);
    assert_eq!(harness.saves(), 2);
}

#[test]
fn starts_its_reading_over_only_after_a_delay_it_reported() {
    let harness = Harness::started(Options::default());
    for _ in 0..10 {
        harness.check(40.0);
    }
    assert_eq!(lock(&harness.profiler.delay).longest_ms, 40.0);
    harness.check(150.0);
    assert_eq!(lock(&harness.profiler.delay).longest_ms, 0.0);
    harness.quiet_checks(6);
    assert_eq!(harness.saves(), 1);
}

#[test]
fn rolls_every_fifteen_seconds_and_writes_nothing() {
    let harness = Harness::started(Options::default());
    harness.quiet_checks(ROLL_MS / CHECK_MS);
    assert_eq!(lock(&harness.counts).stopped, [1, 0, 0]);
    assert_eq!(harness.saves(), 0);
    let spans = harness.spans();
    assert_eq!(
        spans,
        [(START_LABEL.to_owned(), 1), (ROLL_LABEL.to_owned(), 1)]
    );
    assert!(!harness.folder.path().join("profiles").exists());
}

#[test]
fn writes_the_text_of_the_profile_as_it_is() {
    let text = format!(" {}\n", profile_of(&[2, 4, 4, 2], 1000));
    let harness = Harness::started(Options {
        text: text.clone(),
        ..Options::default()
    });
    let told = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&told);
    (harness.profiler).set_listener(Some(Arc::new(move |summary| {
        lock(&heard).push(summary.clone())
    })));
    harness.check(120.04);
    let summaries = harness.profiler.summaries();
    assert_eq!(*lock(&told), summaries);
    let file = summaries[0].file.clone().unwrap();
    assert!(
        file.ends_with("main-2026-11-24T04-00-02-000Z.cpuprofile"),
        "{file}"
    );
    assert_eq!(fs::read_to_string(file).unwrap(), text);
    let mut summary = serde_json::to_value(&summaries[0]).unwrap();
    summary["file"] = json!("saved");
    assert_eq!(
        js::stringify(&summary),
        concat!(
            r#"{"detectedAt":"2026-11-24T04:00:02.000Z","maxDelayMs":120,"slowSpans":[],"stalledChecks":1,"#,
            r#""longestBusyRunMs":2,"topFrames":[{"functionName":"parseTranscript","#,
            r#""location":"agent/transcript-parser.js:42","selfMs":2}],"#,
            r#""heaviestStack":["dispatch ipc/router.js:10","parseTranscript agent/transcript-parser.js:42"],"#,
            r#""profileMs":2000,"saveMs":0,"summaryMs":0,"file":"saved"}"#
        )
    );
}

#[test]
fn folds_stalls_inside_the_cooldown_into_one_save() {
    let harness = Harness::started(Options::default());
    harness.check(100.0);
    harness.check(200.0);
    harness.check(90.0);
    assert_eq!(harness.saves(), 1);
    let stops = lock(&harness.counts).live_after_stop.len();
    harness.quiet_checks(3);
    assert_eq!(harness.saves(), 2);
    assert_eq!(lock(&harness.counts).live_after_stop.len(), stops + 1);
    let summary = &harness.profiler.summaries()[1];
    assert_eq!(
        (summary.max_delay_ms.get(), summary.stalled_checks),
        (200.0, 2)
    );
}

#[test]
fn summarises_back_to_the_check_before_the_stall() {
    // A second idle, 3.9 s busy, 0.1 s idle. The last 3 s alone would say 2.9 s.
    let samples: Vec<u64> = [vec![2; 10], vec![4; 39], vec![2]].concat();
    let harness = Harness::started(Options {
        text: profile_of(&samples, 100_000).to_string(),
        ..Options::default()
    });
    harness.check_after(3_900.0, 5_000);
    let summary = &harness.profiler.summaries()[0];
    assert_eq!(
        summary.profile.longest_busy_run_ms,
        Some(Number::new(3_900.0))
    );
}

#[test]
fn summarises_at_least_the_last_three_seconds() {
    // 4 s busy, 2.8 s busy, and 0.1 s idle after each.
    let samples: Vec<u64> = [vec![4; 40], vec![2], vec![4; 28], vec![2]].concat();
    let harness = Harness::started(Options {
        text: profile_of(&samples, 100_000).to_string(),
        ..Options::default()
    });
    harness.check(150.0);
    let summary = &harness.profiler.summaries()[0];
    assert_eq!(
        summary.profile.longest_busy_run_ms,
        Some(Number::new(2_800.0))
    );
}

#[test]
fn takes_a_delay_little_longer_than_its_own_work_for_its_own() {
    for (delay_ms, saves) in [(122.0, 1), (122.5, 2)] {
        let harness = Harness::started(Options {
            stop_ms: 90,
            ..Options::default()
        });
        harness.check(200.0);
        harness.check(delay_ms);
        harness.quiet_checks(5);
        assert_eq!(harness.saves(), saves, "{delay_ms}");
    }
}

#[test]
fn keeps_the_last_fifty_stalls() {
    let harness = Harness::started(Options::default());
    for index in 0..52 {
        harness.check_after(f64::from(100 + index), SAVE_COOLDOWN_MS);
    }
    let summaries = harness.profiler.summaries();
    let ends = [&summaries[0], &summaries[49]].map(|summary| summary.max_delay_ms.get());
    assert_eq!((summaries.len(), ends), (50, [102.0, 151.0]));
}

#[tokio::test(start_paused = true)]
async fn starts_again_after_a_roll_that_failed() {
    let harness = Harness::new(Options {
        stop_fails_for: Some(0),
        ..Options::default()
    });
    harness.profiler.start();
    harness.check_after(0.0, ROLL_MS);
    assert!(!harness.profiler.is_running());
    harness.profiler.start();
    assert!(harness.profiler.is_running());
    // The timers of the first start are gone.
    assert_eq!(lock(&harness.profiler.timers).len(), 2);
    assert_eq!(lock(&harness.counts).live, 2);
    harness.profiler.stop();
}

#[test]
fn reports_a_stall_whose_profile_could_not_be_written_or_read() {
    let harness = Harness::started(Options::default());
    // A file where the folder has to be.
    fs::write(harness.folder.path().join("profiles"), "").unwrap();
    harness.check(150.0);
    let summary = &harness.profiler.summaries()[0];
    assert_eq!(summary.file, None);
    assert!(!summary.profile.top_frames.is_empty());

    let harness = Harness::started(Options {
        text: "not JSON".to_owned(),
        ..Options::default()
    });
    harness.check(150.0);
    let summary = &harness.profiler.summaries()[0];
    assert!(summary.file.is_some());
    assert_eq!(summary.profile, ProfileSummary::default());
}

#[test]
fn keeps_sixty_profiles_and_no_file_of_somebody_else() {
    let harness = Harness::started(Options::default());
    let folder = harness.folder.path().join("profiles");
    fs::create_dir(&folder).unwrap();
    let old = |number: u32| format!("main-2020-01-01T00-00-{number:02}-000Z.cpuprofile");
    for number in 0..60 {
        fs::write(folder.join(old(number)), "").unwrap();
    }
    fs::write(folder.join("capture-2020.cpuprofile"), "").unwrap();
    fs::write(folder.join("main-notes.txt"), "").unwrap();
    harness.check(150.0);
    assert!(!folder.join(old(0)).exists());
    assert!(folder.join(old(1)).exists());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 62);
}

#[test]
fn stops_both_profiles_when_it_is_switched_off_and_forgets_a_stall_that_waits() {
    let harness = Harness::started(Options::default());
    harness.check(100.0);
    harness.check(120.0);
    assert_eq!(harness.saves(), 1);
    harness.profiler.stop();
    assert_eq!(lock(&harness.counts).live, 0);
    assert!(!harness.profiler.is_running());
    harness.profiler.begin().unwrap();
    harness.check_after(0.0, SAVE_COOLDOWN_MS);
    assert_eq!(harness.saves(), 1);
    // What it found before stays.
    assert_eq!(harness.profiler.summaries().len(), 1);
}

#[test]
fn a_roll_that_fails_ends_it_with_every_profile_stopped() {
    let cases = [(None, Some(0), vec![1, 1, 1]), (Some(2), None, vec![1, 1])];
    for (start_fails_at, stop_fails_for, stopped) in cases {
        let harness = Harness::new(Options {
            start_fails_at,
            stop_fails_for,
            ..Options::default()
        });
        harness.profiler.begin().unwrap();
        harness.check_after(0.0, ROLL_MS);
        assert!(!harness.profiler.is_running());
        assert_eq!(lock(&harness.counts).stopped, stopped);
    }
}

#[test]
fn does_not_start_when_a_profile_cannot() {
    for (start_fails_at, stopped) in [(0, vec![]), (1, vec![1])] {
        let harness = Harness::new(Options {
            start_fails_at: Some(start_fails_at),
            ..Options::default()
        });
        assert!(harness.profiler.begin().is_err());
        assert!(!harness.profiler.is_running());
        assert_eq!(lock(&harness.counts).stopped, stopped);
    }
}

#[test]
fn leaves_its_own_work_out_of_the_slow_spans() {
    let harness = Harness::started(Options::default());
    let monitor = &harness.profiler.parts.monitor;
    for (label, ms) in [
        (SAVE_LABEL, 40.0),
        ("db:transaction", 30.0),
        (ROLL_LABEL, 25.0),
        ("config:project-read", 20.0),
    ] {
        monitor.record_sync_span(label, ms);
    }
    harness.check(150.0);
    let span = |label: &str, ms: f64| SlowSpan {
        label: label.to_owned(),
        ms: Number::new(ms),
    };
    assert_eq!(
        harness.profiler.summaries()[0].slow_spans,
        [
            span("db:transaction", 30.0),
            span("config:project-read", 20.0)
        ]
    );
}

/// The clocks of tokio, which a test moves.
struct TokioClock(Instant);

impl MeasuringClock for TokioClock {
    fn now_ms(&self) -> i64 {
        1_795_492_800_000 + i64::try_from(self.0.elapsed().as_millis()).unwrap()
    }

    fn elapsed_ms(&self) -> f64 {
        self.0.elapsed().as_secs_f64() * 1000.0
    }
}

/// With its timers and no CPU profiler, which is how the app runs it.
#[tokio::test(start_paused = true)]
async fn sees_a_real_stall_and_marks_only_the_window_after_the_save() {
    let clock: Arc<dyn MeasuringClock> = Arc::new(TokioClock(Instant::now()));
    let monitor = Arc::new(LagMonitor::new(Arc::clone(&clock)));
    monitor.start();
    let folder = tempfile::tempdir().unwrap();
    let profiler = Arc::new(StallProfiler::new(StallProfilerParts {
        profiles: None,
        monitor: Arc::clone(&monitor),
        clock,
        files: Arc::new(SystemFiles),
        platform: Platform::current(),
        directory: folder
            .path()
            .join("profiles")
            .to_string_lossy()
            .into_owned(),
    }));
    profiler.start();
    profiler.start();
    sleep(Duration::from_millis(1_500)).await;
    tokio::time::advance(Duration::from_millis(200)).await;
    monitor.record_sync_span("db:transaction", 200.0);
    sleep(Duration::from_millis(12_000)).await;

    let summaries = profiler.summaries();
    assert_eq!(summaries.len(), 1);
    let summary = &summaries[0];
    assert!((200.0..=202.0).contains(&summary.max_delay_ms.get()));
    assert_eq!(summary.slow_spans[0].label, "db:transaction");
    assert_eq!(
        (&summary.file, &summary.profile),
        (&None, &ProfileSummary::default())
    );
    let windows = monitor.report().recent_delay_windows;
    assert!(windows[0].max_ms >= 200.0);
    assert_eq!(windows[0].note, None);
    assert_eq!(windows[1].note.as_deref(), Some(SAVE_NOTE));

    let refused = profiler.capture(500.0).await;
    assert_eq!(
        refused.unwrap_err().to_string(),
        "This build has no CPU profiler."
    );
    profiler.stop();
    assert!(!profiler.is_running());
    monitor.stop();
}

#[tokio::test(start_paused = true)]
async fn captures_a_profile_when_it_is_asked_for_one() {
    let harness = Harness::new(Options::default());
    let started = Instant::now();
    let capture = harness.profiler.capture(1.0).await.unwrap();
    assert_eq!(started.elapsed(), Duration::from_millis(100));
    assert_eq!(capture.duration_ms, 100.0);
    assert_eq!(capture.profile.longest_busy_run_ms, Some(Number::new(1.0)));
    let file = capture.file.unwrap();
    assert!(
        file.ends_with("capture-2026-11-24T04-00-00-000Z.cpuprofile"),
        "{file}"
    );
    assert!(fs::exists(file).unwrap());

    let started = Instant::now();
    assert_eq!(
        harness.profiler.capture(1e9).await.unwrap().duration_ms,
        120_000.0
    );
    assert_eq!(started.elapsed(), Duration::from_secs(120));

    // A profile that cannot be saved is summarised all the same, and one that does not read is an error.
    let harness = Harness::new(Options::default());
    fs::write(harness.folder.path().join("profiles"), "").unwrap();
    let capture = harness.profiler.capture(100.0).await.unwrap();
    assert_eq!((capture.file, capture.profile.top_frames.len()), (None, 1));
    let harness = Harness::new(Options {
        text: "not JSON".to_owned(),
        ..Options::default()
    });
    assert!(harness.profiler.capture(100.0).await.is_err());
}

#[test]
fn says_that_the_old_profiles_cannot_be_listed() {
    let harness = Harness::new(Options::default());
    let log = kangentic_port_fixtures::Log::listen();
    // Nothing was saved yet, so the folder is not there.
    harness.profiler.prune_profiles();
    let warned = log.holding("[stall-profiler] could not list old profiles: ");
    assert_eq!(warned.len(), 1, "{warned:?}");
}
