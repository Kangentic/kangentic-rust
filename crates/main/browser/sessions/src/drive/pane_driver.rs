//! Every tool call that drives a page goes through [`PaneDriver::with_guest`]. It asks the settings, finds the
//! caller's page, connects to it, waits for its turn, and puts a failure into words the agent can use.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::ambiguous_selector::{SelectorCandidate, ambiguous_selector_detail};
use kangentic_browser_cdp::{DriverError, run_with_drive_tier};
use kangentic_shared_domain::browser::browser_crash_kind;
use kangentic_shared_types::BrowserCrashKind;
use tokio::runtime::Handle;
use tokio::sync::{Notify, watch};

pub use kangentic_browser_cdp::DriveTier;

use crate::drive::agent_input::AgentInputSignal;
use crate::drive::drive_failures::{DriveFailures, FailureSources};
use crate::drive::drive_log::{DriveRecord, log_drive};
use crate::drive::drive_queue::{GUEST_DRIVE_WAIT_TIMEOUT, GuestDriveQueues};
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
    ) -> Result<Output, DriveRefusal>
    where
        Output: Send + 'static,
        Work: Future<Output = Result<Output, BodyError>> + Send + 'static,
    {
        let capability = request.capability;
        capability_gate(capability, &request.config)?;
        let entry = self.registry.resolve_target(&request.selector)?;
        let guest = self.registry.resolve_live_guest(&entry)?;
        self.registry.touch(&entry.session_id);
        let log = |queue_depth_at_entry| {
            let now = self.guests.now();
            DriveLog {
                guests: Arc::clone(&self.guests),
                capability,
                caller_session_id: request.selector.caller_session_id.clone(),
                handle: entry.session_id.clone(),
                guest: guest.id,
                queue_depth_at_entry,
                requested_at: now,
                started_at: AtomicI64::new(now),
            }
        };

        if self.is_guest_crashed(&guest) {
            let is_back =
                capability == DriveTier::Navigate && self.revive_crashed_guest(&guest).await;
            if !is_back {
                log(0).write("page-crashed");
                return Err(self.page_crashed(&entry.session_id, guest.id));
            }
        }
        if !guest.driver.attach() {
            self.failures.attach_failed(capability);
            return Err(DriveRefusal::new(
                "cdp-attach-failed",
                "Could not attach the Chrome DevTools Protocol debugger to the Browser pane.",
            ));
        }
        {
            // Without it the calls that wait here go on in any order.
            let _turn = guest.entering.lock().await;
            guest.driver.wait_for_dialog_interception().await;
        }
        guest.driver.ensure_focus_emulation();
        let takes_pane = capability_takes_pane(capability);
        if takes_pane {
            let project = entry.project_id.as_deref();
            self.passkeys
                .mark_agent_control(project, Some(&entry.task_id));
            let _turn = guest.arming.lock().await;
            self.passkeys
                .arm_attached(&guest, PasskeyGuardSurface::Drive)
                .await;
        }

        let log = Arc::new(log(self.queues.depth(guest.id) + 1));
        let work = {
            let (log, guest) = (Arc::clone(&log), Arc::clone(&guest));
            let (input, failures) = (Arc::clone(&self.input), Arc::clone(&self.failures));
            let registry = Arc::clone(&self.registry);
            async move {
                log.start();
                let mut _burst = None;
                if takes_pane {
                    guest.page.give_keyboard_back();
                    let pane_saw_it = input.begin(guest.id, guest.page.host().is_some());
                    _burst = Some(InputBurst {
                        input,
                        guest: guest.id,
                    });
                    if let Some(pane_saw_it) = pane_saw_it {
                        pane_saw_it.wait().await;
                    }
                }
                // As it is now: the pane can have said another size while the call waited.
                let handed = registry.latest(&entry);
                let outcome =
                    run_with_drive_tier(capability, async move { body(guest, handed).await }).await;
                outcome.map_or_else(
                    |error| {
                        let refusal = refusal_of(&error);
                        log.write(refusal.kind);
                        if refusal.kind == "driver-error" {
                            failures.route(&error, capability, &registry.latest(&entry));
                        }
                        Err(refusal)
                    },
                    |output| {
                        log.write("ok");
                        Ok(output)
                    },
                )
            }
        };
        let lock_wait = request.lock_wait.unwrap_or(GUEST_DRIVE_WAIT_TIMEOUT);
        self.queues
            .run(guest.id, lock_wait, work)
            .await
            .unwrap_or_else(|busy| {
                if !busy.body_started {
                    log.start();
                }
                log.write("pane-busy");
                Err(DriveRefusal::new("pane-busy", busy.to_string()))
            })
    }
}
