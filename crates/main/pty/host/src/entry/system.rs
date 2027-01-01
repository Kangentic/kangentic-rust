//! The host on this computer: `initialize(message)` with real terminals, programs and files.
//!
//! Nothing here decides anything. It can start agents and end processes. What it may start is the choice of the program that runs
//! it ([`Starts`]).

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::{Clock, SystemClock};
use kangentic_agent_common::process::{Processes, SystemProcesses};
use kangentic_agent_common::shared::child_env::child_process_env;
use kangentic_agent_common::shared::process_liveness::is_process_alive;
use kangentic_agent_common::utility_process::event_loop_watchdog::{
    EventLoopWatchdogOptions, SpanLabels, start_event_loop_watchdog,
};
use kangentic_config::platform::{AppNapActivity, system_app_nap};
use kangentic_core_link::LinkError;
use kangentic_diagnostics::clock::{MeasuringClock, SystemMeasuringClock};
use kangentic_diagnostics::lag::event_loop_lag::{LagMonitor, SpanRelay};
use kangentic_diagnostics::lag::round_trip_probe::RoundTripProbe;
use kangentic_diagnostics::lag::span_layer::SpanTimingLayer;
use kangentic_pty_output::buffer::grid::Grid;
use kangentic_pty_output::buffer::headless_frame::GridSize;
use kangentic_pty_output::process_tag::readers::system::system_reader;
use kangentic_pty_output::process_tag::readers::tool::SystemTools;
use kangentic_pty_output::process_tag::reap::TaggedReaper;
use kangentic_remote_hosts::hosting::host_router::ssh_connection;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::helper::helper_server::{CoreEvents, PtyCore};
use kangentic_remote_link::process::{
    ProgramEnv, ProgramStart, ProgramStarter as SshStarter, RunningProgram,
};
use kangentic_remote_link::protocol::messages::PtyEvent;
use kangentic_remote_link::system_programs::SystemPrograms;
use kangentic_run_guard::RunGuard;
use kangentic_shared_domain::js;
use tokio::runtime::Handle;
use tracing_subscriber::layer::SubscriberExt as _;

use super::log::{HostLog, tell_of_crashes};
use super::ssh_programs::stop_tree;
use super::{CoreWiring, HostEnd, HostParts, RemoteParts, run_host};
use crate::core::agent::TerminalAgent;
use crate::core::handle::PtyHostCore;
use crate::core::terminal::TerminalStarter;
use crate::core::{
    CoreDeps, CoreParts, LoadOrphanApi, PromptDrafts, ReaperSurroundings, TaggedProcesses,
    TraceTerminal,
};
use crate::handled_errors::{EmitEvent, HostHandledErrors};
use crate::host_link::Outbox;
use crate::processes::process_table::HostProcessTable;
#[cfg(windows)]
use crate::processes::process_table::{ListWindows, list_windows_processes};
use crate::protocol::{FromHost, HostEvent};
use crate::spawn::cli_runs::PinRun;
use crate::spawn::service::{LocalSpawnService, SpawnService};
use crate::spawn::starter::ProgramStarter;
use crate::spawn::worker_service::WorkerSpawnService;
use crate::system_terminals::SystemTerminals;
use crate::transcripts::sink::HostTranscripts;
use crate::transcripts::store::TranscriptStoreOptions;
use crate::worker_thread::relay_worker_span;

/// `COALESCE_MS`
const COALESCE: Duration = Duration::from_millis(250);

/// `agentRegistry.get(name)`
pub type AgentNamed = Box<dyn Fn(&str) -> Option<Rc<dyn TerminalAgent>>>;

/// What the host takes from the crates of the screens and the agents. It is made on the thread of the core.
pub struct ScreenParts<G> {
    pub new_grid: Box<dyn Fn(GridSize) -> G + Send>,
    pub drafts: Box<dyn PromptDrafts>,
    pub agent_of: AgentNamed,
}

/// What this host starts programs with.
pub struct Starts {
    pub processes: Arc<dyn Processes>,
    pub terminals: Box<dyn TerminalStarter + Send>,
    /// Whether it reaches other computers.
    pub has_ssh: bool,
}

impl Default for Starts {
    /// Whatever it is asked to.
    fn default() -> Self {
        Self {
            processes: Arc::new(SystemProcesses),
            terminals: Box::new(SystemTerminals),
            has_ssh: true,
        }
    }
}

struct NoSsh;

impl SshStarter for NoSsh {
    fn start(&self, _start: ProgramStart) -> Result<RunningProgram, RemoteError> {
        Err(RemoteError::new("spawn ssh EPERM"))
    }
}

/// The host as a program runs it. Call it once in a process, which it logs for from then on. `is_development` is
/// `__KANGENTIC_DEV__`: with it the host tells the app of slow work and traces its terminals.
///
/// # Errors
/// As [`run_host`].
pub async fn run_system_host<G: Grid + 'static>(
    guard: &RunGuard,
    is_development: bool,
    starts: Starts,
    make_screens: impl FnOnce() -> ScreenParts<G> + Send + 'static,
) -> Result<HostEnd, LinkError> {
    let outbox = Arc::<Outbox>::default();
    tell_of_crashes(Arc::clone(&outbox));
    // In every build: the watchdog's line names the step that held the thread.
    let timing = SpanTimingLayer::new(Arc::clone(LagMonitor::global()));
    let subscriber = tracing_subscriber::registry()
        .with(HostLog(Arc::clone(&outbox)))
        .with(timing);
    // A program that logs somewhere already keeps doing so.
    let _ = tracing::subscriber::set_global_default(subscriber);
    let remote = remote_parts(starts.has_ssh);
    let parts = HostParts {
        make_core: Box::new(move |wiring| core_parts(wiring, is_development, starts, make_screens)),
        remote,
    };
    run_host(guard, outbox, parts).await
}

/// The core of the program on an SSH host, with real terminals and programs. `tell` takes what it says.
///
/// As in the original it has less than the core of the app's own host: it keeps no transcript, starts programs on its
/// own thread, and nobody hears that a reap has left its line. Its windows are the app's, behind the link, so each has
/// a port.
///
/// # Errors
/// The system gave no thread.
pub fn core_on_a_host<G: Grid + 'static>(
    tell: CoreEvents,
    coalesce: Duration,
    make_screens: impl FnOnce() -> ScreenParts<G> + Send + 'static,
) -> std::io::Result<Arc<dyn PtyCore>> {
    let emit: EmitEvent = Arc::new(move |event| tell(PtyEvent::from(&event)));
    let core = PtyHostCore::start(move || parts_on_a_host(emit, coalesce, make_screens()))?;
    Ok(Arc::new(core))
}

fn parts_on_a_host<G>(
    emit: EmitEvent,
    coalesce: Duration,
    screens: ScreenParts<G>,
) -> CoreParts<G> {
    let monitor = Arc::clone(LagMonitor::global());
    let measuring: Arc<dyn MeasuringClock> = Arc::new(SystemMeasuringClock::default());
    let errors = Arc::new(HostHandledErrors::new(Arc::clone(&emit)));
    let starter = ProgramStarter::system(Arc::new(SystemProcesses), None, Arc::clone(&monitor));
    let own = Arc::clone(&starter.own);
    let programs: Rc<dyn SpawnService> = Rc::new(LocalSpawnService::new(
        Arc::clone(&emit),
        Arc::new(|_| None),
        starter,
    ));
    let table = Rc::new(process_table(&programs, &errors));
    let agent_of = screens.agent_of;
    let deps = CoreDeps {
        platform: Platform::current(),
        clock: Arc::new(SystemClock),
        emit,
        errors,
        resolve_agent: Box::new(move |_, name| agent_of(name.filter(|name| !name.is_empty())?)),
        transcripts: None,
        coalesce,
        terminals: Box::new(SystemTerminals),
        windows: None,
        own,
        load_orphan_api: None,
        list_processes: HostProcessTable::lister(&table),
        list_before_kill: None,
        programs,
        create_reaper: Some(Box::new(|surroundings| Some(reaper(surroundings)))),
        batch_started: Arc::new(|_| {}),
        is_alive: Rc::new(|pid| is_process_alive(&SystemProcesses, pid)),
        own_pids: own_pids(),
        monitor,
        probe: Arc::new(RoundTripProbe::new(Arc::clone(&measuring), false)),
        probe_clock: measuring,
        trace: None,
    };
    CoreParts {
        new_grid: screens.new_grid,
        drafts: screens.drafts,
        create_app_nap: None,
        deps,
    }
}

/// What starts the `ssh` of this computer, and the variables it gets. It has to be called inside a tokio runtime.
#[must_use]
pub fn ssh_programs() -> (Arc<dyn SshStarter>, ProgramEnv) {
    let stop = stop_tree(
        Arc::new(SystemProcesses),
        Platform::current(),
        Handle::current(),
    );
    (
        Arc::new(SystemPrograms::new(stop)),
        Arc::new(|| child_process_env([])),
    )
}

fn remote_parts(has_ssh: bool) -> RemoteParts {
    let (programs, env) = ssh_programs();
    let programs = if has_ssh { programs } else { Arc::new(NoSsh) };
    RemoteParts {
        connect_to: ssh_connection(Arc::clone(&programs), Arc::clone(&env)),
        programs,
        env,
    }
}

fn core_parts<G>(
    wiring: CoreWiring,
    is_development: bool,
    starts: Starts,
    make_screens: impl FnOnce() -> ScreenParts<G>,
) -> CoreParts<G> {
    let CoreWiring {
        init,
        guard,
        outbox,
        emit,
        errors,
        terminals,
    } = wiring;
    let monitor = Arc::clone(LagMonitor::global());
    // First, so that it also sees what holds the thread while the rest is made.
    watch_the_thread(&outbox, &monitor);
    tell_of_slow_work(is_development, &outbox, &monitor);
    let screens = make_screens();
    let on_slow_span = is_development
        .then(|| relay_worker_span(Arc::clone(&monitor), slow_spans_to(Arc::clone(&outbox))));
    let measuring: Arc<dyn MeasuringClock> = Arc::new(SystemMeasuringClock::default());
    let transcripts = TranscriptStoreOptions {
        guard,
        errors: Arc::clone(&errors),
        monitor: Arc::clone(&monitor),
        clock: Arc::clone(&measuring),
    };
    let starter =
        ProgramStarter::system(starts.processes, init.main_executable, Arc::clone(&monitor));
    let own = Arc::clone(&starter.own);
    let (load_orphan_api, pin_run) = orphan_api();
    let programs: Rc<dyn SpawnService> = Rc::new(WorkerSpawnService::on_a_thread(
        Arc::clone(&emit),
        pin_run,
        starter,
        on_slow_span.clone(),
    ));
    let table = Rc::new(process_table(&programs, &errors));
    let agent_of = screens.agent_of;
    let on_batch = Arc::clone(&outbox);
    let deps = CoreDeps {
        platform: Platform::current(),
        clock: Arc::new(SystemClock),
        emit,
        errors,
        resolve_agent: Box::new(move |_, name| agent_of(name.filter(|name| !name.is_empty())?)),
        transcripts: Some(Rc::new(HostTranscripts::on_a_thread(
            transcripts,
            on_slow_span,
        ))),
        coalesce: COALESCE,
        terminals: starts.terminals,
        windows: Some(terminals),
        own,
        load_orphan_api: Some(load_orphan_api),
        list_processes: HostProcessTable::lister(&table),
        list_before_kill: Some(HostProcessTable::lister(&table)),
        programs,
        create_reaper: Some(Box::new(|surroundings| Some(reaper(surroundings)))),
        batch_started: Arc::new(move |method| on_batch.post(FromHost::BatchStarted(method))),
        is_alive: Rc::new(|pid| is_process_alive(&SystemProcesses, pid)),
        own_pids: own_pids(),
        monitor,
        probe: Arc::new(RoundTripProbe::new(Arc::clone(&measuring), is_development)),
        probe_clock: measuring,
        trace: is_development.then(|| traces_to(outbox)),
    };
    CoreParts {
        new_grid: screens.new_grid,
        drafts: screens.drafts,
        create_app_nap: Some(Box::new(|reporter, on_state_change| {
            AppNapActivity::new(system_app_nap(), reporter, Some(on_state_change))
        })),
        deps,
    }
}

/// `startEventLoopWatchdog({ prefix: '[pty-host]' })`, on the thread it is called on.
fn watch_the_thread(outbox: &Arc<Outbox>, monitor: &Arc<LagMonitor>) {
    let outbox = Arc::clone(outbox);
    let options = EventLoopWatchdogOptions {
        prefix: "[pty-host]".to_owned(),
        write: Arc::new(move |line| outbox.write_stderr(line.trim_end())),
        ..EventLoopWatchdogOptions::default()
    };
    // It goes on without the value.
    let _ = start_event_loop_watchdog(options, Arc::clone(monitor) as Arc<dyn SpanLabels>);
}

fn slow_spans_to(outbox: Arc<Outbox>) -> SpanRelay {
    Arc::new(move |label, ms| {
        outbox.post(FromHost::SlowSpan {
            label: label.to_owned(),
            ms: js::round(ms),
        });
    })
}

/// Only a build for developers asks for it.
fn tell_of_slow_work(is_development: bool, outbox: &Arc<Outbox>, monitor: &Arc<LagMonitor>) {
    if !is_development {
        return;
    }
    monitor.relay_slow_sync_spans(Some(slow_spans_to(Arc::clone(outbox))));
    monitor.start();
    let outbox = Arc::clone(outbox);
    monitor.set_record_sink(Some(Arc::new(move |record, _| {
        if record.is_block() {
            outbox.post(FromHost::LagRecord(record.clone()));
        }
        Ok(())
    })));
}

fn traces_to(outbox: Arc<Outbox>) -> TraceTerminal {
    Box::new(move |session_id, event, detail| {
        outbox.post(FromHost::Event(HostEvent::Trace {
            session_id: session_id.to_owned(),
            event: event.to_owned(),
            detail: Some(detail),
            ts: SystemClock.now_ms().into(),
        }));
    })
}

fn reaper(surroundings: ReaperSurroundings) -> Arc<dyn TaggedProcesses> {
    let tools = SystemTools::new(child_process_env([]).into_iter().collect());
    Arc::new(TaggedReaper::new(system_reader(tools), surroundings))
}

/// `loadWin32OrphanApi()`, and what holds on to a run with it once it is loaded. The core asks for neither away from
/// Windows.
#[cfg(windows)]
fn orphan_api() -> (LoadOrphanApi, PinRun) {
    use std::sync::OnceLock;

    use kangentic_agent_common::shared::child_tree_stop::Unpin;
    use kangentic_remote_link::error::RemoteError;

    use crate::processes::dead_root_orphans::{OrphanApi, SystemOrphans};

    let loaded = Arc::<OnceLock<SystemOrphans>>::default();
    let for_runs = Arc::clone(&loaded);
    let load = move || {
        let api = SystemOrphans::load().map_err(|error| RemoteError::new(error.to_string()))?;
        // A second load is of the same library, so the first one does.
        let _ = loaded.set(api.clone());
        Ok(Rc::new(api) as Rc<dyn OrphanApi>)
    };
    let pin_run = move |pid| -> Option<Unpin> { for_runs.get()?.pin_run(pid) };
    (Box::new(load), Arc::new(pin_run))
}

#[cfg(not(windows))]
fn orphan_api() -> (LoadOrphanApi, PinRun) {
    use kangentic_remote_link::error::RemoteError;

    let load = || Err(RemoteError::new("Only Windows has it"));
    (Box::new(load), Arc::new(|_| None))
}

fn process_table(
    programs: &Rc<dyn SpawnService>,
    errors: &Arc<HostHandledErrors>,
) -> HostProcessTable {
    #[cfg(windows)]
    let list_windows: Option<ListWindows> = Some(Box::new(|| Box::pin(list_windows_processes())));
    #[cfg(not(windows))]
    let list_windows = None;
    let programs = Rc::clone(programs);
    HostProcessTable::new(
        list_windows,
        Box::new(move || programs.list_processes()),
        Arc::clone(errors),
    )
}

/// This process and the one that started it.
fn own_pids() -> Vec<u32> {
    std::iter::once(std::process::id())
        .chain(parent_pid())
        .collect()
}

/// `process.ppid`
#[cfg(windows)]
fn parent_pid() -> Option<u32> {
    use kangentic_pty_output::process_tag::readers::system::SystemWindows;
    use kangentic_pty_output::process_tag::readers::windows::WindowsApi;

    let own = std::process::id();
    let rows = SystemWindows.list_processes();
    rows.iter()
        .find(|row| row.pid == own)
        .map(|row| row.parent_pid)
}

#[cfg(not(windows))]
fn parent_pid() -> Option<u32> {
    Some(std::os::unix::process::parent_id())
}

#[cfg(test)]
mod tests {
    use kangentic_diagnostics::lag::event_loop_lag::{EventLoopLagSpike, LagRecord};
    use kangentic_remote_link::process::ProgramInput;
    use serde_json::{Map, json};

    use super::*;
    use crate::host_link::OutboxItem;

    async fn said(outbox: &Outbox) -> Vec<OutboxItem> {
        outbox.close();
        let items = outbox.next(0).await;
        items
            .iter()
            .map(|item| serde_json::from_str(item.get()).unwrap())
            .collect()
    }

    /// A preview starts its host like this, so that it reaches no other computer.
    // runs-here: without ssh there is nothing that could start a program.
    #[tokio::test]
    async fn a_host_without_ssh_starts_no_program_for_another_computer() {
        let start = ProgramStart {
            // Should the refusal ever go, this still names nothing that could run.
            program: "kangentic-no-such-program".to_owned(),
            args: Vec::new(),
            folder: None,
            env: Default::default(),
            input: ProgramInput::Closed,
            reads_output: false,
            leads_group: false,
        };
        let Err(error) = remote_parts(false).programs.start(start) else {
            panic!("a program was started");
        };
        assert_eq!(error.message, "spawn ssh EPERM");
    }

    #[tokio::test]
    async fn the_app_hears_how_long_a_slow_step_of_the_host_took_in_whole_milliseconds() {
        let outbox = Arc::<Outbox>::default();
        slow_spans_to(Arc::clone(&outbox))("pty:spawn", 12.6);
        assert_eq!(
            said(&outbox).await,
            [OutboxItem::Message(FromHost::SlowSpan {
                label: "pty:spawn".to_owned(),
                ms: 13_u32.into(),
            })]
        );
    }

    #[tokio::test]
    async fn a_step_of_a_terminal_reaches_the_app_with_the_time_it_happened() {
        let outbox = Arc::<Outbox>::default();
        let mut detail = Map::new();
        detail.insert("cols".to_owned(), json!(80));
        traces_to(Arc::clone(&outbox))("session-1", "resize", detail.clone());
        let items = said(&outbox).await;
        let [
            OutboxItem::Message(FromHost::Event(HostEvent::Trace {
                session_id,
                event,
                detail: told,
                ts,
            })),
        ] = &items[..]
        else {
            panic!("{items:?}");
        };
        assert_eq!(
            (session_id.as_str(), event.as_str()),
            ("session-1", "resize")
        );
        assert_eq!(told.as_ref(), Some(&detail));
        assert!(serde_json::to_value(ts).unwrap().as_f64().unwrap() > 0.0);
    }

    /// A slow span travels by itself, so only a stall is passed on as a record.
    #[tokio::test]
    async fn a_development_build_tells_the_app_of_slow_spans_and_of_stalls() {
        let outbox = Arc::<Outbox>::default();
        let monitor = Arc::new(LagMonitor::new(Arc::new(SystemMeasuringClock::default())));
        tell_of_slow_work(false, &outbox, &monitor);
        assert!(!monitor.is_timing_sync_work());

        tell_of_slow_work(true, &outbox, &monitor);
        monitor.record_sync_span("pty:write", 500.0);
        let spike: EventLoopLagSpike =
            serde_json::from_value(json!({ "at": "2026-11-23T19:22:34.471Z", "lagMs": 95 }))
                .unwrap();
        monitor.relay_record("worker", &LagRecord::Spike(spike.clone()));
        monitor.stop();
        assert_eq!(
            said(&outbox).await,
            [
                OutboxItem::Message(FromHost::SlowSpan {
                    label: "pty:write".to_owned(),
                    ms: 500_u32.into(),
                }),
                OutboxItem::Message(FromHost::LagRecord(LagRecord::Spike(spike))),
            ]
        );
    }

    // runs-here: it reads the list of processes and starts none.
    #[test]
    fn the_host_knows_itself_and_its_parent_as_processes_it_may_never_end() {
        let own = own_pids();
        assert_eq!(own.len(), 2);
        assert_eq!(own[0], std::process::id());
        assert_ne!(own[1], own[0]);
        #[cfg(unix)]
        assert_eq!(own[1], std::os::unix::process::parent_id());
    }

    // runs-here: its one child ends by itself when its input is closed.
    #[cfg(windows)]
    #[test]
    fn a_run_can_be_held_on_to_once_the_calls_of_windows_are_loaded() {
        let (load, pin_run) = orphan_api();
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "set /p line="])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        assert!(pin_run(child.id()).is_none());
        assert!(load().is_ok());
        assert!(pin_run(child.id()).is_some());
        // Another program may have the id of one that this host did not start.
        assert!(pin_run(std::process::id()).is_none());
        drop(child.stdin.take());
        child.wait().unwrap();
    }

    // runs-here: it reads the list of processes and starts none.
    #[cfg(windows)]
    #[tokio::test]
    async fn the_list_of_processes_of_windows_has_this_program() {
        let programs: Rc<dyn SpawnService> = Rc::new(LocalSpawnService::new(
            Arc::new(|_| {}),
            Arc::new(|_| None),
            crate::spawn::testing::starter_over(&Arc::default(), Platform::current()),
        ));
        let errors = Arc::new(HostHandledErrors::new(Arc::new(|_| {})));
        let table = Rc::new(process_table(&programs, &errors));
        let rows = HostProcessTable::lister(&table)().await;
        assert!(rows.iter().any(|row| row.pid == std::process::id()));
    }

    #[cfg(unix)]
    #[tokio::test]
    #[ignore = "needs the VM"]
    async fn the_core_on_an_ssh_host_runs_a_shell_and_tells_how_it_ended() {
        use crate::core::tests::Drafts;
        use crate::core::tests::screen::ScreenGrid;

        let folder = tempfile::tempdir().unwrap();
        let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
        let core = core_on_a_host(
            // The test is over when nothing listens any more.
            Arc::new(move |event| drop(tell.send(event))),
            Duration::from_millis(10),
            || ScreenParts {
                new_grid: Box::new(ScreenGrid::new),
                drafts: Box::<Drafts>::default(),
                agent_of: Box::new(|_| None),
            },
        )
        .unwrap();
        let params = json!({
            "ptyId": 1, "sessionId": "session-1", "projectId": "project-1", "agentName": null,
            "transient": false, "file": "/bin/sh", "args": ["-c", "exit 7"],
            "cwd": folder.path(), "env": { "PATH": "/usr/bin:/bin" }, "cols": 120, "rows": 30,
            "carryoverFromSessionId": null, "agentSessionIdKnown": false,
        });
        assert!(core.handle_request("spawn", params).await.is_ok());
        let ended = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let event = told.recv().await.unwrap();
                if event.kind() == "exit" {
                    break event;
                }
            }
        })
        .await
        .unwrap();
        let code = ended.get("exitCode").and_then(serde_json::Value::as_i64);
        assert_eq!(code, Some(7));
        // The list it ends what a shell left by has this program in it.
        let listed = core.handle_request("listProcesses", json!({})).await;
        let listed = listed.unwrap().unwrap();
        let rows = listed.as_array().unwrap();
        assert!(rows.iter().any(|row| row["pid"] == std::process::id()));
    }
}
