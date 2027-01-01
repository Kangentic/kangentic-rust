//! `pty-host-entry.ts`: the process of the host, from its start to its end.
//!
//! [`run_host`] is the whole host but for what it is made of, which [`HostParts`] brings. [`system`] makes it of this
//! computer. The program that calls that belongs to the task that joins the screens and the agents to the host.
//!
//! The original's host is a child of the app and ends with it. This one is a process of its own, so it ends by itself
//! when the app is gone: its terminals would otherwise run on with nobody to see them.

pub mod log;
mod remote_screens;
#[cfg(test)]
mod remote_tests;
mod routed;
mod ssh_programs;
pub mod system;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use kangentic_core_link::{Claim, Failure, LinkError, Role, Services, Terminals, WindowId, claim};
use kangentic_pty_output::buffer::grid::Grid;
use kangentic_remote_hosts::hosting::host_router::{
    ConnectTo, HostRouter, HostRouterOptions, ReportHandled,
};
use kangentic_remote_link::Later;
use kangentic_remote_link::connection::system_clock;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::helper::helper_server::PtyCore as _;
use kangentic_remote_link::link::remote_link::{Answer, Reconnect};
use kangentic_remote_link::process::{ProgramEnv, ProgramStarter};
use kangentic_remote_link::protocol::frame_codec::FrameTooLargeError;
use kangentic_remote_link::protocol::messages::PtyCommand;
use kangentic_run_guard::RunGuard;
use serde_json::Value;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};

use self::remote_screens::RemoteScreens;
use self::routed::LocalCore;
use crate::core::CoreParts;
use crate::core::handle::PtyHostCore;
use crate::core::windows::TerminalSnapshot;
use crate::handled_errors::{EmitEvent, HostHandledErrors};
use crate::host_link::{HostPid, NextNews, Outbox, SnapshotOf, TellHost};
use crate::lock;
use crate::protocol::{
    FromHost, HandledErrorCode, HostCommand, HostEvent, HostInit, HostMethod, HostRequest, ToHost,
};

/// `DEFAULT_SHUTDOWN_EXIT_WAIT_MS`: how long a quit waits for the terminals when the app does not say.
const DEFAULT_EXIT_WAIT: Duration = Duration::from_millis(1_300);
/// `MAX_SHUTDOWN_EXIT_WAIT_MS`
const LONGEST_EXIT_WAIT: Duration = Duration::from_millis(10_000);
/// `UNCAUGHT_REPORT_GRACE_MS`: how long a crash waits for its report to reach the app.
const CRASH_REPORT_GRACE: Duration = Duration::from_millis(100);
/// How long the last news of a quit may take to reach the app.
const LAST_NEWS_WAIT: Duration = Duration::from_millis(500);
/// A host the app never speaks to ends after this. The app looks for it as long.
const INIT_WAIT: Duration = crate::host_link::CONNECT_WAIT;
/// How long the host before this one may still take to end.
const CLAIM_WAIT: Duration = Duration::from_secs(10);
const CLAIM_AGAIN: Duration = Duration::from_millis(50);

const NOT_INITIALIZED: &str = "The pty host is not initialized";

/// How long a quit that asked for this many milliseconds waits for the terminals.
fn exit_wait(asked_ms: Option<u64>) -> Duration {
    asked_ms
        .map_or(DEFAULT_EXIT_WAIT, Duration::from_millis)
        .min(LONGEST_EXIT_WAIT)
}

/// How the host ended, which decides its exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostEnd {
    Quit,
    Crashed,
}

impl HostEnd {
    #[must_use]
    pub const fn exit_code(self) -> u8 {
        match self {
            Self::Quit => 0,
            Self::Crashed => 1,
        }
    }
}

/// What the core's parts are made with, on the thread of the core.
pub struct CoreWiring {
    pub init: HostInit,
    pub guard: RunGuard,
    pub outbox: Arc<Outbox>,
    pub emit: EmitEvent,
    pub errors: Arc<HostHandledErrors>,
    /// For [`CoreDeps::windows`](crate::core::CoreDeps::windows).
    pub terminals: Arc<Terminals>,
}

/// Makes the core's parts. Most of them never leave the thread of the core.
pub type MakeCore<G> = Box<dyn FnOnce(CoreWiring) -> CoreParts<G> + Send>;

/// How the host reaches the SSH hosts.
pub struct RemoteParts {
    pub connect_to: ConnectTo,
    /// Starts the `ssh` of each forwarded port.
    pub programs: Arc<dyn ProgramStarter>,
    pub env: ProgramEnv,
}

/// What a host is made of.
pub struct HostParts<G> {
    pub make_core: MakeCore<G>,
    pub remote: RemoteParts,
}

/// Runs the host until the app tells it to quit, is gone, or never comes, or until the host crashes.
///
/// `outbox` takes everything the host says. Whoever starts the host has it too, for its log and its panics.
///
/// # Errors
/// When another host runs for the same data folder and does not end.
pub async fn run_host<G: Grid + 'static>(
    guard: &RunGuard,
    outbox: Arc<Outbox>,
    parts: HostParts<G>,
) -> Result<HostEnd, LinkError> {
    let claim = claim_after_the_last_host(guard).await?;
    let host = Arc::new(Host {
        guard: guard.clone(),
        outbox: Arc::clone(&outbox),
        terminals: claim.terminals(),
        parts: Mutex::new(Some(parts)),
        app: OnceLock::new(),
        running: OnceLock::new(),
        ending: watch::Sender::new(None),
        is_app_gone: watch::Sender::new(false),
    });
    let mut services = Services::new();
    answer_app(&mut services, &host)?;
    let of_host = Arc::clone(&host);
    answer_snapshots(&mut services, move |session_id, settle| {
        of_host.snapshot(session_id, settle)
    })?;
    let mut end = HostEnd::Quit;
    claim
        .serve(services, async { end = host.until_over().await })
        .await;
    outbox.close();
    Ok(end)
}

/// What the links to the hosts report with, by the text of a code. A word that is no code is left out.
fn reports_to(errors: Arc<HostHandledErrors>) -> ReportHandled {
    Arc::new(move |code, error| {
        let code = serde_json::from_value::<HandledErrorCode>(Value::from(code));
        if let Ok(code) = code {
            errors.report(code, error);
        }
    })
}

/// Becomes the terminal host. A host that crashed or quit just now may still be ending.
async fn claim_after_the_last_host(guard: &RunGuard) -> Result<Claim, LinkError> {
    let deadline = Instant::now() + CLAIM_WAIT;
    loop {
        match claim(guard, Role::Terminals) {
            Err(LinkError::AlreadyRunning { .. }) if Instant::now() < deadline => {
                sleep(CLAIM_AGAIN).await
            }
            claimed => return claimed,
        }
    }
}

fn answer_app<G: Grid + 'static>(
    services: &mut Services,
    host: &Arc<Host<G>>,
) -> Result<(), LinkError> {
    services.answer(|_, HostPid| async { Ok(std::process::id()) })?;
    let of_host = Arc::clone(host);
    // All of it is done before the answer, so what is told next comes after it.
    services.answer(move |window, TellHost(messages)| {
        let heard = of_host.check_app(window);
        if heard.is_ok() {
            for message in messages {
                of_host.hear(message);
            }
        }
        async { heard }
    })?;
    let of_host = Arc::clone(host);
    services.answer(move |window, NextNews { after }| {
        let host = Arc::clone(&of_host);
        async move {
            host.check_app(window)?;
            Ok(host.outbox.next(after).await)
        }
    })?;
    let of_host = Arc::clone(host);
    services.on_window_gone(move |window| {
        if of_host.app.get() == Some(&window) {
            of_host.is_app_gone.send_replace(true);
            of_host.end(DEFAULT_EXIT_WAIT);
        }
    });
    Ok(())
}

/// Answers what windows ask about the terminals of a core. The app does this too, for a core of its own.
///
/// # Errors
/// When the services answer to one of the names already.
pub fn answer_windows(
    services: &mut Services,
    core: impl Fn() -> Option<PtyHostCore> + Send + Sync + 'static,
) -> Result<(), LinkError> {
    answer_snapshots(services, move |session_id, settle| {
        Some(snapshot_of(&core()?, session_id, settle))
    })
}

/// `ask` asks in the call, so that a window's questions keep their order. It gives `None` before there is a core.
fn answer_snapshots(
    services: &mut Services,
    ask: impl Fn(&str, bool) -> Option<Later<Result<TerminalSnapshot, Failure>>> + Send + Sync + 'static,
) -> Result<(), LinkError> {
    services.answer(move |_, SnapshotOf { session_id, settle }| {
        let snapshot = ask(&session_id, settle);
        async move {
            snapshot
                .ok_or_else(|| Failure::new("Error", NOT_INITIALIZED))?
                .await
        }
    })
}

fn snapshot_of(
    core: &PtyHostCore,
    session_id: &str,
    settle: bool,
) -> Later<Result<TerminalSnapshot, Failure>> {
    let snapshot = core.snapshot(session_id, settle);
    Box::pin(async move {
        let ended = || Failure::new("Error", "The pty host core has ended");
        snapshot.await.ok_or_else(ended)
    })
}

struct Running {
    core: PtyHostCore,
    router: HostRouter,
    screens: Arc<RemoteScreens>,
}

struct Host<G> {
    guard: RunGuard,
    outbox: Arc<Outbox>,
    terminals: Arc<Terminals>,
    /// Until the app has told what it needs.
    parts: Mutex<Option<HostParts<G>>>,
    /// The first connection that spoke as the app.
    app: OnceLock<WindowId>,
    running: OnceLock<Running>,
    /// How long the quit may wait for the terminals, once there is one.
    ending: watch::Sender<Option<Duration>>,
    is_app_gone: watch::Sender<bool>,
}

impl<G: Grid + 'static> Host<G> {
    fn snapshot(
        &self,
        session_id: &str,
        settle: bool,
    ) -> Option<Later<Result<TerminalSnapshot, Failure>>> {
        let Running { core, screens, .. } = self.running.get()?;
        let on_a_host = screens.snapshot(session_id, settle);
        Some(on_a_host.unwrap_or_else(|| snapshot_of(core, session_id, settle)))
    }

    /// The app is whoever speaks as the app first. Nobody else may drive the terminals.
    fn check_app(&self, window: WindowId) -> Result<(), Failure> {
        if *self.app.get_or_init(|| window) == window {
            Ok(())
        } else {
            Err(Failure::new("Error", "The pty host has an app already"))
        }
    }

    fn hear(&self, message: ToHost) {
        match message {
            ToHost::Init(init) => {
                if let Err(error) = self.initialize(init) {
                    self.outbox.crash(&error);
                }
            }
            ToHost::Request { id, request } => self.request(id, &request),
            ToHost::Command(HostCommand::Shutdown { exit_wait_ms }) => {
                self.end(exit_wait(exit_wait_ms));
            }
            ToHost::Command(
                command @ (HostCommand::SetRendererFocus { .. }
                | HostCommand::ForgetRenderer { .. }),
            ) => {
                // The hosts learn what is shown from `RemoteScreens`, as soon as a window asks for it.
                if let Some(Running { core, .. }) = self.running.get() {
                    core.handle_command(PtyCommand::from(&command));
                }
            }
            ToHost::Command(command) => {
                if let Some(Running { router, .. }) = self.running.get()
                    && let Err(error) = router.handle_command(&PtyCommand::from(&command))
                {
                    // Nothing in the original catches this one, so it ends the host there too.
                    let error = RemoteError::named(FrameTooLargeError::NAME, error.to_string());
                    self.outbox.crash(&error);
                }
            }
        }
    }

    /// `initialize(message)`
    fn initialize(&self, init: HostInit) -> Result<(), RemoteError> {
        let Some(HostParts { make_core, remote }) = lock(&self.parts).take() else {
            tracing::warn!("[pty-host] the app initialized the host twice");
            return Ok(());
        };
        // The app and the host each have a data folder from somewhere. Two different ones are a defect.
        let refused =
            |why: String| RemoteError::new(format!("The projects folder was refused: {why}"));
        let projects =
            RunGuard::new(Path::new(&init.projects_dir)).map_err(|why| refused(why.to_string()))?;
        // What is opened is `projects` in this host's own data folder.
        if projects.data_dir() != self.guard.data_dir().join("projects") {
            return Err(refused(
                "it is not in the data folder of this host".to_owned(),
            ));
        }
        let outbox = Arc::clone(&self.outbox);
        let emit: EmitEvent = Arc::new(move |event| outbox.post(FromHost::Event(event)));
        let errors = Arc::new(HostHandledErrors::new(Arc::clone(&emit)));
        let wiring = CoreWiring {
            init,
            guard: self.guard.clone(),
            outbox: Arc::clone(&self.outbox),
            emit: Arc::clone(&emit),
            errors: Arc::clone(&errors),
            terminals: Arc::clone(&self.terminals),
        };
        let core = PtyHostCore::start(move || make_core(wiring)).map_err(|error| {
            let code = format!("{:?}", error.kind());
            RemoteError::new(error.to_string()).with_code(code)
        })?;
        let shown = Arc::<OnceLock<Weak<RemoteScreens>>>::default();
        let router = HostRouter::new(HostRouterOptions {
            core: Arc::new(LocalCore {
                core: core.clone(),
                screens: Arc::clone(&shown),
            }),
            emit: Arc::new(move |event| {
                // One of a newer helper means nothing to this app.
                if let Some(event) = HostEvent::read(event) {
                    emit(event);
                }
            }),
            connect_to: remote.connect_to,
            log: Arc::new(|line| tracing::info!("{line}")),
            report_handled: reports_to(errors),
            reconnect: Reconnect::default(),
            clock: system_clock(),
            programs: remote.programs,
            env: remote.env,
        });
        let screens = RemoteScreens::new(router.hub().clone(), Arc::clone(&self.terminals));
        // Set once, here.
        let _ = shown.set(Arc::downgrade(&screens));
        // The parts were there until now, so nothing is running yet.
        let _ = self.running.set(Running {
            core,
            router,
            screens,
        });
        self.outbox.post(FromHost::Ready);
        Ok(())
    }

    /// `dispatchRequest(message)`
    fn request(&self, id: u64, request: &HostRequest) {
        let outbox = Arc::clone(&self.outbox);
        let reply = move |answer: Answer| outbox.post(FromHost::Reply { id, answer });
        let Some(Running { core, router, .. }) = self.running.get() else {
            return reply(Err(RemoteError::new(NOT_INITIALIZED)));
        };
        let (method, params) = (request.method(), request.params());
        if method != HostMethod::Remote && !router.hub().owns_request(method.as_str(), &params) {
            // The core answers on its own thread, so the answer to a start comes before what the terminal prints.
            return core.request(request.clone(), Box::new(reply));
        }
        let answer = router.handle_request(method.as_str(), params, None);
        tokio::spawn(async move { reply(answer.await) });
    }

    /// The first reason to end counts.
    fn end(&self, wait: Duration) {
        self.ending.send_if_modified(|ending| {
            let is_first = ending.is_none();
            ending.get_or_insert(wait);
            is_first
        });
    }

    async fn until_over(&self) -> HostEnd {
        tokio::select! {
            biased;
            () = self.outbox.crashed() => {
                sleep(CRASH_REPORT_GRACE).await;
                HostEnd::Crashed
            }
            () = self.until_quit() => HostEnd::Quit,
        }
    }

    /// Waits for the reason to quit, and then does what `shutdown(exitWaitMs)` does.
    async fn until_quit(&self) {
        let mut ending = self.ending.subscribe();
        let mut asked = async || {
            ending
                .wait_for(Option::is_some)
                .await
                .ok()
                .and_then(|wait| *wait)
        };
        let wait = match timeout(INIT_WAIT, asked()).await {
            Ok(wait) => wait,
            Err(_) if self.running.get().is_none() => return,
            Err(_) => asked().await,
        };
        let Some(Running { core, router, .. }) = self.running.get() else {
            return;
        };
        let wait = wait.unwrap_or(DEFAULT_EXIT_WAIT);
        router.begin_shutdown();
        // The limit is for a core whose thread is held up.
        let _ = timeout(wait + LAST_NEWS_WAIT, core.wait_to_exit(wait)).await;
        let mut is_app_gone = self.is_app_gone.subscribe();
        let told = async {
            tokio::select! {
                () = self.outbox.emptied() => {}
                _ = is_app_gone.wait_for(|is_gone| *is_gone) => {}
            }
        };
        // After this long the program ends, told or not.
        let _ = timeout(LAST_NEWS_WAIT, told).await;
    }
}
