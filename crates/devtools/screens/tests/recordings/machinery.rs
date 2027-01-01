//! The real parts of the tools as the app puts them together, in a folder of their own.

use std::fs;
use std::net::{Ipv4Addr, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_browser_cdp::DiskShotFiles;
use kangentic_browser_sessions::cookies::{CookieJar, CookieJarError};
use kangentic_devtools::cookie_jars::{BrowserProfiles, CookieJars};
use kangentic_devtools::lag::cpu_profile::{CpuProfiles, ProfileError, RunningProfile};
use kangentic_devtools::lag::host::{
    LagJournalHost, LagJournalHostParts, StartupTimeline, StartupTimelineSink,
};
use kangentic_devtools::lag::journal::lag_journal_directory;
use kangentic_devtools::lag::stall_profiler::{
    StallProfiler, StallProfilerParts, stall_profile_directory,
};
use kangentic_devtools::preview::lockfile::Lockfiles;
use kangentic_devtools::reply::Unexpected;
use kangentic_devtools::scroll_latency::ProcessorTimes;
use kangentic_devtools::server::app::{
    AppContext, InspectedApp, InspectedSessions, MainWindow, NativeMenu,
};
use kangentic_devtools::server::{InspectionParts, InspectionServer};
use kangentic_devtools::terminal::trace::{
    TerminalTraceEvent, TerminalTraceListener, TerminalTraceProcess, TerminalTraceSource,
    terminal_trace_file_path,
};
use kangentic_devtools_screens::install::{
    Bridge, Launch, Machinery, SystemMachinery, TerminalRecorders, TerminalTrace,
};
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_diagnostics::logs::append_queue::AppendQueue;
use kangentic_shared_types::ProcessMetrics;
use serde_json::{Map, Value};
use tokio::runtime::Runtime;
use tokio::time::sleep;

/// An app that has nothing yet.
struct NoApp;

#[async_trait]
impl InspectedApp for NoApp {
    fn main_window(&self) -> Option<MainWindow> {
        None
    }

    fn allows_unsafe_operations(&self) -> bool {
        false
    }

    fn sessions(&self) -> Option<Arc<dyn InspectedSessions>> {
        None
    }

    fn project_root(&self) -> Option<String> {
        None
    }

    fn project_id(&self) -> Option<String> {
        None
    }

    fn context(&self) -> Option<AppContext> {
        None
    }

    fn version(&self) -> String {
        "9.9.9".to_owned()
    }

    fn quit(&self) {}

    fn run_on_main(&self, work: Box<dyn FnOnce() + Send>) {
        work();
    }

    fn process_metrics(&self) -> ProcessMetrics {
        unreachable!("nothing asks for them")
    }

    fn native_menu(&self) -> Option<NativeMenu> {
        None
    }

    fn close_native_menu(&self) -> bool {
        false
    }

    fn detail_owners(&self) -> Value {
        Value::Null
    }

    fn workflow_engine_stats(&self) -> Option<Map<String, Value>> {
        None
    }

    async fn retrieval_sync_work(&self) -> Option<Result<Value, Unexpected>> {
        None
    }

    fn terminal_trace(&self, _: Option<&str>) -> Vec<TerminalTraceEvent> {
        Vec::new()
    }
}

/// What the parts would ask of the computer and do not here.
struct Nothing;

impl Processes for Nothing {
    fn spawn(&self, _: &str, _: &[String], _: &SpawnOptions) -> Child {
        unreachable!("nothing is started here")
    }

    fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
        Ok(())
    }
}

impl BrowserProfiles for Nothing {
    fn open(&self, _: &str) -> Result<Arc<dyn CookieJar>, CookieJarError> {
        unreachable!("no cookies are asked for")
    }
}

impl ProcessorTimes for Nothing {
    fn read(&self) -> IndexMap<String, f64> {
        IndexMap::new()
    }
}

impl StartupTimeline for Nothing {
    fn set_sink(&self, _: Option<StartupTimelineSink>) {}
}

impl CpuProfiles for Nothing {
    fn start(&self) -> Result<Box<dyn RunningProfile>, ProfileError> {
        Ok(Box::new(Nothing))
    }
}

impl RunningProfile for Nothing {
    fn stop(self: Box<Self>) -> Result<String, ProfileError> {
        Ok(String::new())
    }
}

#[derive(Default)]
struct Trace(Mutex<Vec<TerminalTraceListener>>);

impl TerminalTrace for Trace {
    fn add_listener(&self, listener: TerminalTraceListener) {
        self.0.lock().unwrap().push(listener);
    }

    fn record(&self, _: &str, _: &str, _: Map<String, Value>, _: i64) {}
}

struct Made {
    machinery: SystemMachinery,
    queue: AppendQueue,
    trace: Arc<Trace>,
    /// How often a sample asked for the sessions.
    sampled: Arc<AtomicUsize>,
    /// What the page was told: true to attach.
    attached: Arc<Mutex<Vec<bool>>>,
}

/// A runtime whose time stands still until everything waits.
fn runtime() -> Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
}

/// The parts over one folder, made outside the runtime, as the app's window makes its calls.
fn made(folder: &str, runtime: &Runtime) -> Made {
    let platform = Platform::current();
    let handle = runtime.handle().clone();
    let queue = AppendQueue::new(Arc::new(SystemFiles), handle.clone());
    let monitor = Arc::new(LagMonitor::new(Arc::new(SystemMeasuringClock::default())));
    let profiles = stall_profile_directory(folder, platform);
    let stall_profiler = Arc::new(StallProfiler::new(StallProfilerParts {
        profiles: Some(Arc::new(Nothing)),
        monitor: Arc::clone(&monitor),
        clock: Arc::new(SystemMeasuringClock::default()),
        files: Arc::new(SystemFiles),
        platform,
        directory: profiles.clone(),
    }));
    let journal = Arc::new(LagJournalHost::new(LagJournalHostParts {
        monitor: Arc::clone(&monitor),
        stall_profiler: Arc::clone(&stall_profiler),
        startup: Arc::new(Nothing),
        page: Arc::new(|| None),
        queue: queue.clone(),
        files: Arc::new(SystemFiles),
        clock: Arc::new(SystemClock),
    }));
    let launch = Launch {
        config_dir: folder.to_owned(),
        platform,
        started_at_ms: 1_795_492_800_000,
        pid: 4242,
        version: "9.9.9".to_owned(),
        runs_on: IndexMap::new(),
    };
    let trace = Arc::new(Trace::default());
    let sampled = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&sampled);
    let terminals = TerminalRecorders::new(
        Arc::clone(&trace) as Arc<dyn TerminalTrace>,
        Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            None
        }),
        queue.clone(),
        &launch,
        Arc::new(SystemClock),
        handle.clone(),
    );
    let server = InspectionServer::new(
        Arc::new(NoApp),
        InspectionParts {
            cookie_jars: CookieJars {
                profiles: Arc::new(Nothing),
                files: Arc::new(SystemFiles),
                clock: Arc::new(SystemClock),
                platform,
                user_data: folder.to_owned(),
            },
            monitor,
            stall_profiler: Arc::clone(&stall_profiler),
            journal: Arc::clone(&journal),
            census: None,
            processor_times: Arc::new(Nothing),
            frame_rows: Arc::new(|_, _, _| Vec::new()),
            files: Arc::new(SystemFiles),
            clock: Arc::new(SystemClock),
            platform,
            profile_directory: profiles,
            page_behind: Arc::new(|| None),
        },
    );
    let attached: Arc<Mutex<Vec<bool>>> = Arc::default();
    let told = Arc::clone(&attached);
    let machinery = SystemMachinery {
        launch,
        attach: Box::new(move |is_wanted| told.lock().unwrap().push(is_wanted)),
        terminals,
        journal,
        stall_profiler,
        server,
        lockfiles: Lockfiles {
            files: Arc::new(SystemFiles),
            shots: Arc::new(DiskShotFiles),
            processes: Arc::new(Nothing),
            clock: Arc::new(SystemClock),
            platform,
        },
        runtime: handle.clone(),
        server_runtime: handle,
    };
    Made {
        machinery,
        queue,
        trace,
        sampled,
        attached,
    }
}

fn resize() -> TerminalTraceEvent {
    TerminalTraceEvent {
        ts: 0,
        source: TerminalTraceSource::Main,
        process: TerminalTraceProcess::PtyHost,
        session_id: "session-1".to_owned(),
        event: "pty-resize".to_owned(),
        detail: None,
    }
}

#[test]
fn keeps_the_trace_of_the_terminals_and_drops_the_samples_that_wait() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_str().unwrap();
    let runtime = runtime();
    let made = made(path, &runtime);
    // The app tells its listeners inside its runtime.
    let _inside = runtime.enter();
    fs::create_dir_all(folder.path().join("logs")).unwrap();
    made.machinery.listen_to_terminals();
    let listeners = made.trace.0.lock().unwrap().clone();
    let tell = || {
        for listener in &listeners {
            listener(&resize());
        }
    };
    let wait = || runtime.block_on(async { sleep(Duration::from_secs(5)).await });

    tell();
    wait();
    assert_eq!(made.sampled.load(Ordering::SeqCst), 1);
    made.queue.wait_until_written();
    let file = terminal_trace_file_path(path, Platform::current());
    assert!(fs::read_to_string(file).unwrap().contains("pty-resize"));

    tell();
    made.machinery.stop_sampling();
    wait();
    assert_eq!(made.sampled.load(Ordering::SeqCst), 1);
}

#[test]
fn starts_and_stops_the_journal_the_profiler_and_the_page() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_str().unwrap();
    let runtime = runtime();
    let made = made(path, &runtime);

    made.machinery.start_journal(true, IndexMap::new());
    made.machinery.stop_journal("quit");
    made.queue.wait_until_written();
    let journals = lag_journal_directory(path, Platform::current());
    let written: String = fs::read_dir(journals)
        .unwrap()
        .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect();
    assert!(written.contains("9.9.9"), "{written}");
    assert!(written.contains("quit"), "{written}");

    assert!(!made.machinery.is_profiling());
    made.machinery.start_profiler();
    assert!(made.machinery.is_profiling());
    made.machinery.stop_profiler();
    assert!(!made.machinery.is_profiling());

    made.machinery.attach_page();
    made.machinery.detach_page();
    assert_eq!(*made.attached.lock().unwrap(), [true, false]);
}

#[test]
fn listens_for_a_tool_and_says_where_in_the_lockfile_of_the_project() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_str().unwrap();
    let runtime = runtime();
    let made = made(path, &runtime);
    let to = |port: u16| TcpStream::connect((Ipv4Addr::LOCALHOST, port));
    let _inside = runtime.enter();

    let port = made.machinery.start_server().unwrap();
    drop(to(port).unwrap());
    let bridge = Bridge {
        project_root: path.to_owned(),
        port,
        worktree_path: "/repo/worktree".to_owned(),
        project_id: "project-1".to_owned(),
    };
    made.machinery.write_lockfile(&bridge);
    let written = made.machinery.lockfiles.read(path).unwrap();
    assert_eq!(
        (written.port.get(), written.pid.get()),
        (f64::from(port), 4242.0)
    );
    assert_eq!(written.worktree_path, "/repo/worktree");
    assert_eq!(written.project_root, path);
    assert_eq!(written.project_id, "project-1");
    assert_eq!(written.kangentic_version, "9.9.9");

    made.machinery.remove_lockfile(path);
    assert!(made.machinery.lockfiles.read(path).is_none());
    made.machinery.stop_server();
    runtime.block_on(async { sleep(Duration::from_millis(10)).await });
    assert!(to(port).is_err());
}
