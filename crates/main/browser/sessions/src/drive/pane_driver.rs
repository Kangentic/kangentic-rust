//! Every tool call that drives a page goes through [`PaneDriver::with_guest`]. It asks the settings, finds the
//! caller's page, waits for its turn, connects to the page, and puts a failure into words the agent can use.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::ambiguous_selector::{SelectorCandidate, ambiguous_selector_detail};
use kangentic_browser_cdp::{DriverError, run_with_drive_tier};
use kangentic_shared_domain::browser::browser_crash_kind;
use kangentic_shared_domain::js;
use kangentic_shared_types::BrowserCrashKind;
use tokio::runtime::Handle;
use tokio::sync::{Notify, watch};
use tokio::time::{Instant, timeout_at};

pub use kangentic_browser_cdp::DriveTier;

use crate::drive::agent_input::AgentInputSignal;
use crate::drive::drive_failures::{DriveFailures, FailureSources};
use crate::drive::drive_log::{DriveRecord, log_drive};
use crate::drive::drive_queue::{GUEST_DRIVE_WAIT_TIMEOUT, GuestBusyError, GuestDriveQueues};
use crate::drive::navigation::{NAVIGATE_TIMEOUT, NavigationRefusedByPageError};
use crate::drive::passkeys::{PasskeyGuard, PasskeyGuardSurface};
use crate::drive::targets::{TargetRefusal, TargetSelector};
use crate::registry::guest_stores::{GuestCrashes, GuestId};
use crate::registry::guests::{Guest, Guests};
use crate::registry::{BrowserPaneEntry, PaneRegistry};
use crate::sync::lock;
use kangentic_shared_domain::browser::ResolvedBrowserAutomationConfig;

pub(crate) const SETTINGS_HINT: &str = "Settings -> Browser automation";

const PANE_NOT_FOCUSED_DETAIL: &str = "The Browser pane does not hold keyboard focus, so the key was not sent. It \
     would have reached whatever does, such as the user's terminal. Pass a selector so the element that should get \
     the key is clicked first, in the same call. If you already passed one, focus left the pane after the click. \
     Keys sent before this point in the call were delivered, so account for them before retrying.";

/// What a call says when the driver let go of the page since the one before it. Each call that only watches a page
/// of the user's ends with that, so each one after the first says it.
///
/// Without it an agent reads an empty list of requests as "there were none", and times a page that it believes is
/// still slowed.
pub const USERS_PAGE_NOTE: &str = "The user has this page, so Kangentic let go of it since your last call. Its \
     console and network history starts again with this call, and any throttle, request delay or armed dialog answer \
     you had set is gone. A call that locks the pane, such as a click or a navigation, keeps hold of the page until \
     the user next clicks or types in it.";

/// Whether a call locks the page: the user's clicks and keys do not reach it meanwhile.
#[must_use]
pub fn capability_takes_pane(capability: DriveTier) -> bool {
    capability != DriveTier::Observe
}

/// Why a call did not do its work, as the agent reads it.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{detail}")]
pub struct DriveRefusal {
    pub kind: &'static str,
    pub detail: String,
    /// For a selector that matched several elements: how many, and what they are.
    pub total: Option<f64>,
    pub candidates: Option<Vec<SelectorCandidate>>,
}

impl DriveRefusal {
    pub fn new(kind: &'static str, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            total: None,
            candidates: None,
        }
    }
}

impl From<TargetRefusal> for DriveRefusal {
    fn from(refusal: TargetRefusal) -> Self {
        Self::new(refusal.kind, refusal.detail)
    }
}

/// What a call found or did.
#[derive(Debug, Clone, PartialEq)]
#[must_use = "the note is told once, so whoever drops it leaves the agent untold"]
pub struct Driven<Output> {
    pub data: Output,
    /// What the agent has to know beside it: [`USERS_PAGE_NOTE`].
    pub note: Option<&'static str>,
}

/// What the work of a call can fail with.
#[derive(Debug, Clone, thiserror::Error)]
pub enum BodyError {
    #[error(transparent)]
    Driver(#[from] DriverError),
    #[error(transparent)]
    NavigationRefused(#[from] NavigationRefusedByPageError),
    /// Anything else, in words for the agent.
    #[error("{0}")]
    Other(String),
}

fn refusal_of(error: &BodyError) -> DriveRefusal {
    match error {
        BodyError::Driver(DriverError::KeyboardFocusNotInGuest(_)) => {
            DriveRefusal::new("pane-not-focused", PANE_NOT_FOCUSED_DETAIL)
        }
        BodyError::Driver(DriverError::AmbiguousSelector(error)) => DriveRefusal {
            kind: "ambiguous-selector",
            detail: ambiguous_selector_detail(error),
            total: Some(error.total),
            candidates: Some(error.candidates.clone()),
        },
        BodyError::NavigationRefused(error) => {
            DriveRefusal::new("navigation-refused-by-page", error.to_string())
        }
        BodyError::Driver(DriverError::PageNotAnswering(error)) => {
            DriveRefusal::new("page-not-answering", error.to_string())
        }
        BodyError::Driver(_) | BodyError::Other(_) => {
            DriveRefusal::new("driver-error", error.to_string())
        }
    }
}

/// What the settings say to a call. A tool that shows something before it reaches the page asks this first.
///
/// # Errors
/// When the setting for this is off.
pub fn capability_gate(
    capability: DriveTier,
    config: &ResolvedBrowserAutomationConfig,
) -> Result<(), DriveRefusal> {
    let (is_allowed, kind, what) = if !config.enabled {
        return Err(DriveRefusal::new(
            "automation-disabled",
            format!("Browser automation is turned off. Enable it in {SETTINGS_HINT}."),
        ));
    } else {
        match capability {
            DriveTier::Observe => return Ok(()),
            DriveTier::Interact => (
                config.allow_interaction,
                "interaction-disabled",
                "Interaction (click / type / keypress / drag) is turned off (observe-only mode). Enable \"Allow \
                 interaction\"",
            ),
            DriveTier::Navigate => (
                config.allow_navigation,
                "navigation-disabled",
                "Navigation is turned off. Enable \"Allow navigation\"",
            ),
            DriveTier::Eval => (
                config.allow_eval,
                "eval-disabled",
                "Eval (arbitrary JavaScript) is turned off. Enable \"Allow eval\"",
            ),
        }
    };
    if is_allowed {
        return Ok(());
    }
    Err(DriveRefusal::new(
        kind,
        format!("{what} in {SETTINGS_HINT}."),
    ))
}

/// One call on a page.
#[derive(Debug, Clone)]
pub struct DriveRequest {
    pub selector: TargetSelector,
    pub capability: DriveTier,
    pub config: ResolvedBrowserAutomationConfig,
    /// How long it may take with its wait in the queue. [`GUEST_DRIVE_WAIT_TIMEOUT`] when missing.
    pub lock_wait: Option<Duration>,
}

/// Says that the call ended, also when its work panics.
struct InputBurst {
    input: Arc<AgentInputSignal>,
    guest: GuestId,
}

impl Drop for InputBurst {
    fn drop(&mut self) {
        self.input.end(self.guest);
    }
}

/// What the drive log says of one call.
struct DriveLog {
    guests: Arc<Guests>,
    capability: DriveTier,
    caller_session_id: Option<String>,
    handle: String,
    guest: GuestId,
    queue_depth_at_entry: usize,
    requested_at: i64,
    started_at: AtomicI64,
}

impl DriveLog {
    fn start(&self) {
        self.started_at.store(self.guests.now(), Ordering::SeqCst);
    }

    fn write(&self, outcome: &str) {
        let started_at = self.started_at.load(Ordering::SeqCst);
        log_drive(&DriveRecord {
            capability: self.capability,
            caller_session_id: self.caller_session_id.as_deref(),
            handle: &self.handle,
            guest: self.guest,
            queue_depth_at_entry: self.queue_depth_at_entry,
            waited_ms: started_at - self.requested_at,
            duration_ms: self.guests.now() - started_at,
            outcome,
        });
    }
}

/// The page did not get ready in the time of the call. The call's own work never ran.
fn page_not_ready(lock_wait: Duration) -> DriveRefusal {
    let seconds = js::round(lock_wait.as_secs_f64()).max(1.0);
    DriveRefusal::new(
        "page-not-answering",
        format!(
            "The page did not answer within {seconds}s, so its own code is probably still running. Nothing was sent \
             to it. Use kangentic_browser_wait for an element the finished page shows, then make this call again."
        ),
    )
}

/// How far a call is. It is one value, because its work and its caller's time limit run on two threads, and the answer
/// has to fit what the work does from then on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// It waits for its turn, or for the pane to know of it.
    Waiting,
    /// It has its turn, and the page is not ready for it yet.
    Preparing,
    /// Its own work runs.
    Running,
    /// Its answer holds the note that the page was let go.
    Told,
    /// The caller has its answer, and the work may still run.
    Answered,
}

/// One call, from its place in the queue to its end. Its work can outlive its caller, so both hold this.
struct Call {
    log: DriveLog,
    registry: Arc<PaneRegistry>,
    passkeys: Arc<PasskeyGuard>,
    failures: Arc<DriveFailures>,
    guest: Arc<Guest>,
    entry: BrowserPaneEntry,
    selector: TargetSelector,
    capability: DriveTier,
    lock_wait: Duration,
    /// When its time is over.
    deadline: Instant,
    stage: Mutex<Stage>,
}

impl Call {
    /// # Errors
    /// When the page closed while the call waited, with why it did and what the caller has now.
    fn still_there(&self) -> Result<(), DriveRefusal> {
        if !self.guest.is_destroyed() {
            return Ok(());
        }
        self.log.write("surface-gone");
        Err(closed_surface(&self.registry, &self.selector, &self.entry))
    }

    /// Goes on to this stage. `false` when the caller has its answer already.
    fn enter(&self, next: Stage) -> bool {
        let mut stage = lock(&self.stage);
        let is_open = *stage != Stage::Answered;
        if is_open {
            *stage = next;
        }
        is_open
    }

    /// Connects to the page and guards it. Only in the call's own turn: the call before it lets go of a user's
    /// page at its end, and a press of the user can end the agent's hold while a call waits.
    async fn prepare(&self) -> Result<(), DriveRefusal> {
        let guest = &self.guest;
        if !guest.driver.attach() {
            self.failures.attach_failed(self.capability);
            return Err(DriveRefusal::new(
                "cdp-attach-failed",
                "Could not attach the Chrome DevTools Protocol debugger to the Browser pane.",
            ));
        }
        // A page busy in its own code answers only when that code ends. The call is over then, so its work never
        // runs while the page's dialogs go to nobody, and the next call gets its turn.
        let intercepts = guest.driver.wait_for_dialog_interception();
        let is_ready = timeout_at(self.deadline, intercepts).await.is_ok();
        self.still_there()?;
        if !is_ready {
            // A call that was answered has its line in the log.
            if self.enter(Stage::Answered) {
                self.log.write("page-not-answering");
            }
            return Err(page_not_ready(self.lock_wait));
        }
        let takes_pane = capability_takes_pane(self.capability);
        // A call that only watches connects to a user's page each time, and the page would hear of a focus and a
        // blur that nobody made.
        if takes_pane || !self.passkeys.is_users_page(guest) {
            guest.driver.ensure_focus_emulation();
        }
        if takes_pane {
            let project = self.entry.project_id.as_deref();
            self.passkeys
                .mark_agent_control(project, Some(&self.entry.task_id));
            self.passkeys
                .arm_attached(guest, PasskeyGuardSurface::Drive)
                .await;
        }
        self.still_there()?;
        if !self.enter(Stage::Running) {
            // Its caller was told that nothing reached the page.
            return Err(page_not_ready(self.lock_wait));
        }
        Ok(())
    }

    fn succeeded<Output>(&self, data: Output) -> Driven<Output> {
        self.log.write("ok");
        // A caller that waits no longer would never hear of it, so it stays for the next one.
        let mut stage = lock(&self.stage);
        let is_told = *stage != Stage::Answered && self.passkeys.take_let_go_notice(&self.guest);
        if is_told {
            *stage = Stage::Told;
        }
        Driven {
            data,
            note: is_told.then_some(USERS_PAGE_NOTE),
        }
    }

    fn failed(&self, error: &BodyError) -> DriveRefusal {
        // First, because whatever is asked of a closed page fails in words that say nothing else.
        if let Err(closed) = self.still_there() {
            return closed;
        }
        let refusal = refusal_of(error);
        self.log.write(refusal.kind);
        if refusal.kind == "driver-error" {
            let entry = self.registry.latest(&self.entry);
            self.failures.route(error, self.capability, &entry);
        }
        refusal
    }

    /// The call's time is over.
    fn ran_out(&self, busy: GuestBusyError) -> DriveRefusal {
        let reached = std::mem::replace(&mut *lock(&self.stage), Stage::Answered);
        if reached == Stage::Told {
            // The work ended in the same moment, and nobody gets its answer.
            self.guest.was_let_go.store(true, Ordering::SeqCst);
        }
        if !busy.body_started {
            self.log.start();
        }
        if let Err(closed) = self.still_there() {
            return closed;
        }
        match reached {
            Stage::Preparing => self.log.write("page-not-answering"),
            // The work found the page not ready in the same moment, and wrote that down.
            Stage::Answered => {}
            Stage::Waiting | Stage::Running | Stage::Told => {
                self.log.write("pane-busy");
                return DriveRefusal::new("pane-busy", busy.to_string());
            }
        }
        page_not_ready(self.lock_wait)
    }
}

/// What the registry says of a page that is gone. Asked by its handle, which it keeps, and never by its task, which
/// would find the page that took its place.
fn closed_surface(
    registry: &PaneRegistry,
    selector: &TargetSelector,
    entry: &BrowserPaneEntry,
) -> DriveRefusal {
    // Takes the entry out when the close has not come that far yet.
    drop(registry.resolve_live_guest(entry));
    let by_handle = TargetSelector {
        task_id: None,
        session_id: Some(entry.session_id.clone()),
        ..selector.clone()
    };
    match registry.resolve_target(&by_handle) {
        Err(gone) if gone.kind == "surface-gone" => gone.into(),
        _ => DriveRefusal::new(
            "surface-gone",
            format!(
                "Browser surface {} closed while this call waited. Call kangentic_browser_open_pane to open your own \
                 browser again.",
                entry.session_id
            ),
        ),
    }
}

type Revives = Arc<Mutex<HashMap<GuestId, watch::Receiver<Option<bool>>>>>;

/// The parts a [`PaneDriver`] works with.
pub struct PaneDriverParts {
    pub guests: Arc<Guests>,
    pub registry: Arc<PaneRegistry>,
    pub input: Arc<AgentInputSignal>,
    pub queues: Arc<GuestDriveQueues>,
    pub crashes: Arc<GuestCrashes>,
    pub passkeys: Arc<PasskeyGuard>,
    pub failure_sources: FailureSources,
    pub runtime: Handle,
}

pub struct PaneDriver {
    guests: Arc<Guests>,
    registry: Arc<PaneRegistry>,
    input: Arc<AgentInputSignal>,
    queues: Arc<GuestDriveQueues>,
    crashes: Arc<GuestCrashes>,
    passkeys: Arc<PasskeyGuard>,
    failures: Arc<DriveFailures>,
    runtime: Handle,
    /// The pages that are starting again after a crash.
    revives: Revives,
}

impl PaneDriver {
    #[must_use]
    pub fn new(parts: PaneDriverParts) -> Self {
        let failures = DriveFailures::new(
            parts.failure_sources,
            Arc::clone(&parts.guests),
            parts.runtime.clone(),
        );
        Self {
            guests: parts.guests,
            registry: parts.registry,
            input: parts.input,
            queues: parts.queues,
            crashes: parts.crashes,
            passkeys: parts.passkeys,
            failures: Arc::new(failures),
            runtime: parts.runtime,
            revives: Arc::default(),
        }
    }

    /// The page's process is gone.
    #[must_use]
    pub fn is_guest_crashed(&self, guest: &Guest) -> bool {
        self.crashes.reason(guest.id).is_some() || guest.page.is_crashed()
    }

    fn page_crashed(&self, handle: &str, guest: GuestId) -> DriveRefusal {
        let reason = self.crashes.reason(guest);
        let why = match browser_crash_kind(reason.as_deref()) {
            BrowserCrashKind::OutOfMemory => "it ran out of memory",
            BrowserCrashKind::Crashed => "it crashed",
        };
        DriveRefusal::new(
            "page-crashed",
            format!(
                "The page in Browser surface {handle} stopped because {why}. Call kangentic_browser_navigate with a \
                 URL to load it again. The user can also press Reload in the pane."
            ),
        )
    }

    /// Loads a crashed page again, and says whether it came back in time. Callers that come meanwhile share
    /// the one reload, which starts at the call.
    pub fn revive_crashed_guest(
        &self,
        guest: &Arc<Guest>,
    ) -> impl Future<Output = bool> + Send + use<> {
        let mut outcome = self.start_revive(guest);
        async move {
            let settled = outcome.wait_for(Option::is_some).await;
            settled.is_ok_and(|is_back| *is_back == Some(true))
        }
    }

    fn start_revive(&self, guest: &Arc<Guest>) -> watch::Receiver<Option<bool>> {
        let (settle, outcome) = watch::channel(None);
        {
            let mut revives = lock(&self.revives);
            if let Some(running) = revives.get(&guest.id) {
                return running.clone();
            }
            revives.insert(guest.id, outcome.clone());
        }
        let is_ready = Arc::new(Notify::new());
        let ready = Arc::clone(&is_ready);
        let listening = guest
            .page
            .on_dom_ready(Box::new(move || ready.notify_one()));
        let (revives, id) = (Arc::clone(&self.revives), guest.id);
        let finish = move |is_back| {
            lock(&revives).remove(&id);
            settle.send_replace(Some(is_back));
        };
        if guest.page.reload().is_err() {
            finish(false);
            return outcome;
        }
        self.runtime.spawn(async move {
            let is_back = tokio::time::timeout(NAVIGATE_TIMEOUT, is_ready.notified())
                .await
                .is_ok();
            drop(listening);
            finish(is_back);
        });
        outcome
    }

    /// Runs one call's work on the caller's page, one call at a time.
    ///
    /// Work that has started goes on when the caller goes away or runs out of time, as it does in the
    /// original. It has to start other tasks with `kangentic_browser_cdp::start`, which keeps the call's
    /// tier, so that a call that only watches can never act on the page.
    ///
    /// # Errors
    /// With what the agent reads. A panic of the work goes on to the caller.
    pub async fn with_guest<Output, Work>(
        &self,
        request: DriveRequest,
        body: impl FnOnce(Arc<Guest>, BrowserPaneEntry) -> Work + Send + 'static,
    ) -> Result<Driven<Output>, DriveRefusal>
    where
        Output: Send + 'static,
        Work: Future<Output = Result<Output, BodyError>> + Send + 'static,
    {
        let capability = request.capability;
        capability_gate(capability, &request.config)?;
        let entry = self.registry.resolve_target(&request.selector)?;
        let guest = self.registry.resolve_live_guest(&entry)?;
        self.registry.touch(&entry.session_id);
        let asked_at = self.guests.now();
        let log = |queue_depth_at_entry, asked_at| DriveLog {
            guests: Arc::clone(&self.guests),
            capability,
            caller_session_id: request.selector.caller_session_id.clone(),
            handle: entry.session_id.clone(),
            guest: guest.id,
            queue_depth_at_entry,
            requested_at: asked_at,
            started_at: AtomicI64::new(asked_at),
        };

        if self.is_guest_crashed(&guest) {
            let is_back =
                capability == DriveTier::Navigate && self.revive_crashed_guest(&guest).await;
            if guest.is_destroyed() {
                log(0, asked_at).write("surface-gone");
                return Err(closed_surface(&self.registry, &request.selector, &entry));
            }
            if !is_back {
                log(0, asked_at).write("page-crashed");
                return Err(self.page_crashed(&entry.session_id, guest.id));
            }
        }

        let lock_wait = request.lock_wait.unwrap_or(GUEST_DRIVE_WAIT_TIMEOUT);
        let call = Arc::new(Call {
            // The time that a stopped page took to start again is no wait.
            log: log(self.queues.depth(guest.id) + 1, self.guests.now()),
            registry: Arc::clone(&self.registry),
            passkeys: Arc::clone(&self.passkeys),
            failures: Arc::clone(&self.failures),
            guest: Arc::clone(&guest),
            entry,
            selector: request.selector,
            capability,
            lock_wait,
            deadline: Instant::now() + lock_wait,
            stage: Mutex::new(Stage::Waiting),
        });
        let work = {
            let (call, input) = (Arc::clone(&call), Arc::clone(&self.input));
            async move {
                let guest = &call.guest;
                call.log.start();
                call.still_there()?;
                let mut _burst = None;
                if capability_takes_pane(capability) {
                    guest.page.give_keyboard_back();
                    let pane_saw_it = input.begin(guest.id, guest.page.host().is_some());
                    _burst = Some(InputBurst {
                        input,
                        guest: guest.id,
                    });
                    if let Some(pane_saw_it) = pane_saw_it {
                        pane_saw_it.wait().await;
                    }
                    call.still_there()?;
                }
                // After the burst began, so that a press of the user in between is one during a drive.
                call.enter(Stage::Preparing);
                call.prepare().await?;
                // As it is now: the pane can have said another size while the call waited.
                let (page, handed) = (Arc::clone(guest), call.registry.latest(&call.entry));
                let outcome =
                    run_with_drive_tier(capability, async move { body(page, handed).await }).await;
                match outcome {
                    Ok(output) => Ok(call.succeeded(output)),
                    Err(error) => Err(call.failed(&error)),
                }
            }
        };
        let passkeys = Arc::clone(&self.passkeys);
        let (id, page) = (guest.id, guest);
        // A call that only watches connects to a page it does not take. With none left, its user has it alone again.
        let on_idle = move || {
            passkeys.let_go_of_users_page(&page);
        };
        self.queues
            .run(id, lock_wait, work, on_idle)
            .await
            .unwrap_or_else(|busy| Err(call.ran_out(busy)))
    }
}
