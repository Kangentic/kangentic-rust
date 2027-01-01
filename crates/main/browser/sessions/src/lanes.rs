//! Lanes: an agent's page in a hidden window, for as long as no pane shows it.
//!
//! An owner has one page. A pane that comes back takes over from the lane, and a lane ends with the agent it
//! serves. A hidden window that outlives the app's last visible one keeps the app running unseen, so a sweep
//! that closes them all also stops the ones that are only being made.

pub mod design_browser;
pub mod hidden_pages;
pub mod idle_sweep;
pub mod lane_handoff;

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::{CommandError, Subscription};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_shared_content::artifacts::viewer_protocol::ARTIFACT_VIEWER_PARTITION;
use kangentic_shared_domain::browser::{
    browser_partition_for_owner, is_design_agent_browser_owner,
};
use kangentic_shared_types::BrowserOffscreenSurface;
use tokio::runtime::Handle;

use crate::cookies::jar_seeder::JarSeeder;
use crate::drive::agent_input::AgentInputSignal;
use crate::drive::pane_driver::DriveRefusal;
use crate::drive::passkeys::{PasskeyGuard, PasskeyGuardSurface};
use crate::drive::throttle::{describe_throttle, lift};
use crate::host::outside::Reports;
use crate::lanes::hidden_pages::{HiddenPage, HiddenPageRequest, HiddenPageUse, HiddenPages};
use crate::registry::guest_stores::{GuestCrashes, GuestId, ViewportSize};
use crate::registry::guests::{Guest, GuestKind, Guests};
use crate::registry::{
    BrowserSurfaceKind, PaneRegistry, PaneUnregisterReason, RegisterSurface, mint_handle, short,
};
use crate::sync::{guarded, lock};

pub const DEFAULT_LANE_WIDTH: f64 = 1280.0;
pub const DEFAULT_LANE_HEIGHT: f64 = 800.0;

const LANE_ID_PREFIX: &str = "lane_";

/// How long the first page has to load.
const LANE_LOAD_TIMEOUT: Duration = Duration::from_secs(20);

/// How long the sign-ins have to arrive. The page opens without them then.
const JAR_SEED_TIMEOUT: Duration = Duration::from_secs(3);

const LANE_SWEPT_DETAIL: &str = "The browser surface was closed while it was opening: its owner put it away, its page \
    closed itself, the window closed, or the app is quitting. Retry once if you still need it. A quitting app keeps \
    refusing.";

const CLOSING_WINDOWS: &str = "Kangentic is closing its windows. Try again.";

/// Whether a handle names a lane.
#[must_use]
pub fn is_lane_id(handle: &str) -> bool {
    handle.starts_with(LANE_ID_PREFIX)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenLane {
    /// The owner key.
    pub task_id: String,
    pub project_id: String,
    pub owner_session_id: Option<String>,
    pub url: String,
}

/// A lane whose page has loaded.
pub struct OpenedLane {
    pub lane_id: String,
    pub guest: Arc<Guest>,
}

/// The page of a pane that is gone, which goes on with nobody seeing it.
pub struct KeptPage {
    pub guest: Arc<Guest>,
    /// It has the size of a lane already.
    pub window: Arc<dyn HiddenPage>,
}

/// Why a page for one look was not used. The work's own errors are the work's.
#[derive(Debug, thiserror::Error)]
pub enum OneShotError {
    /// In words the user reads.
    #[error(transparent)]
    Refused(#[from] RefusalError),
    /// The page's own error.
    #[error(transparent)]
    Failed(#[from] CommandError),
}

/// A page to look at once, with its owner's sign-ins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotPage {
    pub project_id: String,
    pub owner_key: String,
    pub url: String,
}

/// The artifact viewer's page to take a picture of.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtifactStill {
    pub url: String,
    pub size: ViewportSize,
}

/// What the work on a still gets.
#[derive(Clone)]
pub struct StillPage {
    pub guest: Arc<Guest>,
    window: Arc<dyn HiddenPage>,
    failed_frames: Arc<Mutex<Vec<String>>>,
}

impl StillPage {
    /// Does nothing once the window is gone.
    pub fn resize(&self, size: ViewportSize) {
        if !self.guest.is_destroyed() {
            self.window.resize(size);
        }
    }

    /// The addresses of the frames that did not load, each once.
    #[must_use]
    pub fn failed_frames(&self) -> Vec<String> {
        lock(&self.failed_frames).clone()
    }
}

#[derive(Clone)]
struct Lane {
    lane_id: String,
    owner: String,
    project_id: String,
    owner_session_id: Option<String>,
    guest: Arc<Guest>,
    window: Arc<dyn HiddenPage>,
    /// It was a pane's page before.
    was_kept: bool,
}

/// An owner whose lane has no window yet.
struct Opening {
    /// A later opening of the same owner has another number.
    number: u64,
    owner: String,
    project_id: String,
    owner_session_id: Option<String>,
}

#[derive(Default)]
struct State {
    /// In the order they opened.
    lanes: Vec<Lane>,
    opening: Vec<Opening>,
    one_shots: Vec<(u64, Arc<dyn HiddenPage>)>,
    made: u64,
    /// How many times all windows were closed. Whatever was on its way then gives up.
    sweeps: u64,
}

impl State {
    fn number(&mut self) -> u64 {
        self.made += 1;
        self.made
    }

    fn is_opening(&self, number: u64) -> bool {
        self.opening.iter().any(|opening| opening.number == number)
    }

    fn take_lane(&mut self, lane_id: &str) -> Option<Lane> {
        let place = self.lanes.iter().position(|lane| lane.lane_id == lane_id)?;
        Some(self.lanes.remove(place))
    }
}

type ChangeListener = Arc<dyn Fn() + Send + Sync>;
type ClosedItselfListener = Arc<dyn Fn(&str) + Send + Sync>;
type Keeper = Arc<dyn Fn(GuestId) -> Option<KeptPage> + Send + Sync>;

pub struct LaneManagerParts {
    pub windows: Arc<dyn HiddenPages>,
    pub guests: Arc<Guests>,
    pub registry: Arc<PaneRegistry>,
    pub seeder: Arc<JarSeeder>,
    pub input: Arc<AgentInputSignal>,
    pub crashes: Arc<GuestCrashes>,
    pub passkeys: Arc<PasskeyGuard>,
    pub reports: Arc<dyn Reports>,
    pub runtime: Handle,
}

pub struct LaneManager {
    parts: LaneManagerParts,
    state: Mutex<State>,
    changed: Mutex<Option<ChangeListener>>,
    closed_itself: Mutex<Option<ClosedItselfListener>>,
    keeper: Mutex<Option<Keeper>>,
}

fn swept() -> DriveRefusal {
    DriveRefusal::new("lane-swept", LANE_SWEPT_DETAIL)
}

/// Takes off what an agent or a person had set for the place where the page was.
pub(crate) async fn lay_bare(guest: &Guest) {
    if guest.driver.device_metrics().is_some() {
        guest.driver.clear_device_metrics().await;
    }
    if describe_throttle(guest).is_some() {
        // A page that refuses stays slow, and an agent can lift it.
        lift(guest).await;
    }
}

async fn load_lane_url(guest: &Guest, url: &str) -> Result<(), CommandError> {
    let loaded = tokio::time::timeout(LANE_LOAD_TIMEOUT, guest.page.load(url)).await;
    loaded.unwrap_or_else(|_| {
        Err(CommandError::new(format!(
            "it did not load within {}s. The dev server may be starting, unreachable, or hung.",
            LANE_LOAD_TIMEOUT.as_secs()
        )))
    })
}

/// Closes a page for one look when the look ends, also when it fails or nobody waits for it any more.
struct OneShot<'lanes> {
    lanes: &'lanes LaneManager,
    number: u64,
    guest: Arc<Guest>,
    window: Arc<dyn HiddenPage>,
}

impl Drop for OneShot<'_> {
    fn drop(&mut self) {
        lock(&self.lanes.state)
            .one_shots
            .retain(|(number, _)| *number != self.number);
        self.window.close();
        self.lanes.parts.guests.remove(self.guest.id);
    }
}

impl LaneManager {
    #[must_use]
    pub fn new(parts: LaneManagerParts) -> Self {
        Self {
            parts,
            state: Mutex::default(),
            changed: Mutex::default(),
            closed_itself: Mutex::default(),
            keeper: Mutex::default(),
        }
    }

    /// Called after each change of [`LaneManager::offscreen_surfaces`].
    pub fn set_change_listener(&self, listener: Option<ChangeListener>) {
        *lock(&self.changed) = listener;
    }

    /// Called with the owner of a page that closed itself, as a page does after it sent its form.
    pub fn set_closed_itself_listener(&self, listener: Option<ClosedItselfListener>) {
        *lock(&self.closed_itself) = listener;
    }

    /// Who can keep the page of a pane that goes. It answers with none for a page that ends with its pane, and then the
    /// owner gets a new page at the same address, as in the original.
    pub fn set_keeper(&self, keeper: Option<Keeper>) {
        *lock(&self.keeper) = keeper;
    }

    /// The owner's page, when it was a pane's before.
    #[must_use]
    pub fn kept_page_of(&self, owner: &str) -> Option<Arc<Guest>> {
        let state = lock(&self.state);
        let lane = state
            .lanes
            .iter()
            .find(|lane| lane.was_kept && lane.owner == owner)?;
        (!lane.guest.is_destroyed()).then(|| Arc::clone(&lane.guest))
    }

    /// Makes the page of a pane that goes the owner's lane, inside this call. None when the page cannot be kept, and a
    /// lane that is closed again when somebody ended it meanwhile, because then no other may take its place.
    pub(crate) fn keep_page(self: &Arc<Self>, input: &OpenLane, guest: GuestId) -> Option<String> {
        let keeper = lock(&self.keeper).clone()?;
        let KeptPage { guest, window } = keeper(guest)?;
        let lane_id = mint_handle(LANE_ID_PREFIX);
        let lane = Lane {
            lane_id: lane_id.clone(),
            owner: input.task_id.clone(),
            project_id: input.project_id.clone(),
            owner_session_id: input.owner_session_id.clone(),
            guest: Arc::clone(&guest),
            window: Arc::clone(&window),
            was_kept: true,
        };
        if !self.add_if_only(lane) {
            window.close();
            return None;
        }
        guest.page.set_zoom_factor(1.0);
        self.parts
            .passkeys
            .mark_agent_control(Some(&input.project_id), Some(&input.task_id));
        self.parts.registry.register(RegisterSurface {
            owner_session_id: input.owner_session_id.clone(),
            task_id: input.task_id.clone(),
            project_id: Some(input.project_id.clone()),
            guest: guest.id,
            url: Some(input.url.clone()),
            handle: Some(lane_id.clone()),
            kind: Some(BrowserSurfaceKind::Lane),
            visibility: None,
        });
        // Another thread can have closed it before there was an entry to take out.
        if !self.is_open(&lane_id) {
            self.parts
                .registry
                .unregister(&lane_id, PaneUnregisterReason::LaneDestroyed);
            return Some(lane_id);
        }
        let (lanes, id) = (Arc::downgrade(self), guest.id);
        let (its_lane, owner) = (lane_id.clone(), input.task_id.clone());
        // Also when the page is gone already. A pane may have it again by then.
        guest.keep(guest.page.on_gone(Box::new(move || {
            if let Some(lanes) = lanes.upgrade().filter(|lanes| lanes.is_open(&its_lane)) {
                lanes.page_ended(id, &its_lane, &owner);
            }
        })));
        let passkeys = Arc::clone(&self.parts.passkeys);
        self.parts.runtime.spawn(async move {
            lay_bare(&guest).await;
            passkeys.arm(&guest, PasskeyGuardSurface::Lane).await;
        });
        self.announce();
        Some(lane_id)
    }

    fn add_if_only(&self, lane: Lane) -> bool {
        let mut state = lock(&self.state);
        let is_only = !state.lanes.iter().any(|other| other.owner == lane.owner)
            && !state
                .opening
                .iter()
                .any(|opening| opening.owner == lane.owner);
        if is_only {
            state.lanes.push(lane);
        }
        is_only
    }

    /// A pane has this page again, so it is no lane any more, and stays open.
    pub(crate) fn give_back(&self, guest: GuestId) -> bool {
        let mut state = lock(&self.state);
        let place = state.lanes.iter().position(|lane| lane.guest.id == guest);
        let Some(lane) = place.map(|place| state.lanes.remove(place)) else {
            return false;
        };
        drop(state);
        drop(lane);
        self.announce();
        true
    }

    #[must_use]
    pub fn lane_id_for(&self, owner: &str) -> Option<String> {
        let state = lock(&self.state);
        let lane = state.lanes.iter().find(|lane| lane.owner == owner)?;
        Some(lane.lane_id.clone())
    }

    /// Also true while the lane is only being made.
    #[must_use]
    pub fn has_lane_for(&self, owner: &str) -> bool {
        let state = lock(&self.state);
        state.lanes.iter().any(|lane| lane.owner == owner)
            || state.opening.iter().any(|opening| opening.owner == owner)
    }

    /// The hidden pages a window may show a sign for. A Design agent's is never one of them.
    #[must_use]
    pub fn offscreen_surfaces(&self) -> Vec<BrowserOffscreenSurface> {
        let lanes = lock(&self.state).lanes.clone();
        lanes
            .into_iter()
            .filter(|lane| {
                !is_design_agent_browser_owner(&lane.owner) && !lane.guest.is_destroyed()
            })
            .map(|lane| BrowserOffscreenSurface {
                driving: self.parts.input.is_driving(lane.guest.id),
                task_id: lane.owner,
            })
            .collect()
    }

    fn announce(&self) {
        let listener = lock(&self.changed).clone();
        if let Some(listener) = listener {
            guarded("[browser-lane] lane-change listener", || listener());
        }
    }

    /// An agent began or ended a burst on this page. No pane shows it, so nobody else says so.
    pub fn announce_drive(&self, guest: GuestId) {
        let is_shown = lock(&self.state).lanes.iter().any(|lane| {
            lane.guest.id == guest
                && !lane.guest.is_destroyed()
                && !is_design_agent_browser_owner(&lane.owner)
        });
        if is_shown {
            self.announce();
        }
    }

    /// A lane's window, while it is there.
    #[must_use]
    pub fn window(&self, lane_id: &str) -> Option<Arc<dyn HiddenPage>> {
        let state = lock(&self.state);
        let lane = state.lanes.iter().find(|lane| lane.lane_id == lane_id)?;
        (!lane.guest.is_destroyed()).then(|| Arc::clone(&lane.window))
    }

    pub(crate) const fn runtime(&self) -> &Handle {
        &self.parts.runtime
    }

    /// Opens the owner's one lane. It starts at the call, and goes on when nobody waits for it.
    ///
    /// # Errors
    /// When the owner has a page, the page does not load, or somebody closes it meanwhile.
    pub fn open(
        self: &Arc<Self>,
        input: OpenLane,
    ) -> impl Future<Output = Result<OpenedLane, DriveRefusal>> + Send + use<> {
        let started = self.reserve(&input).map(|number| {
            let lane_id = mint_handle(LANE_ID_PREFIX);
            let jar = browser_partition_for_owner(Some(&input.project_id), Some(&input.task_id));
            tracing::info!(
                "[browser-lane] open lane={lane_id} task={} partition={jar}",
                short(&input.task_id)
            );
            let seeding = self
                .parts
                .seeder
                .sync_from_identity(&jar, Some(&input.project_id));
            let lanes = Arc::clone(self);
            self.parts.runtime.spawn(async move {
                // The page opens without the sign-ins when they take too long.
                let _ = tokio::time::timeout(JAR_SEED_TIMEOUT, seeding).await;
                let opened = lanes.open_reserved(number, lane_id, jar, input).await;
                lock(&lanes.state)
                    .opening
                    .retain(|opening| opening.number != number);
                opened
            })
        });
        async move {
            match started {
                Ok(opening) => opening.await.unwrap_or_else(|_| Err(swept())),
                Err(refusal) => Err(refusal),
            }
        }
    }

    fn reserve(&self, input: &OpenLane) -> Result<u64, DriveRefusal> {
        let mut state = lock(&self.state);
        if let Some(lane) = state.lanes.iter().find(|lane| lane.owner == input.task_id) {
            return Err(DriveRefusal::new(
                "surface-exists",
                format!(
                    "This task already has a browser surface ({}). A task has exactly one. Drive it by passing that \
                     handle as sessionId, or omit sessionId and it resolves by default.",
                    lane.lane_id
                ),
            ));
        }
        if state
            .opening
            .iter()
            .any(|opening| opening.owner == input.task_id)
        {
            return Err(DriveRefusal::new(
                "surface-opening",
                "A browser surface for this owner is already opening. Retry in a moment.",
            ));
        }
        let number = state.number();
        state.opening.push(Opening {
            number,
            owner: input.task_id.clone(),
            project_id: input.project_id.clone(),
            owner_session_id: input.owner_session_id.clone(),
        });
        Ok(number)
    }

    async fn open_reserved(
        self: &Arc<Self>,
        number: u64,
        lane_id: String,
        jar: String,
        input: OpenLane,
    ) -> Result<OpenedLane, DriveRefusal> {
        let did_not_load = |error: &CommandError| {
            let detail = format!("The lane could not load {}: {error}", input.url);
            DriveRefusal::new("lane-load-failed", detail)
        };
        if !lock(&self.state).is_opening(number) {
            return Err(swept());
        }
        let request = HiddenPageRequest {
            purpose: HiddenPageUse::Lane,
            jar: jar.clone(),
            size: ViewportSize {
                width: DEFAULT_LANE_WIDTH,
                height: DEFAULT_LANE_HEIGHT,
            },
        };
        let window = match self.parts.windows.open(request).await {
            Ok(window) => window,
            Err(error) if lock(&self.state).is_opening(number) => {
                self.forget_control(&input.project_id, &input.task_id);
                return Err(did_not_load(&error));
            }
            Err(_) => return Err(swept()),
        };
        let guest = self
            .parts
            .guests
            .add(GuestKind::HiddenWindow, &jar, window.page());
        self.parts.reports.mark_browser_guest(guest.id);
        self.parts.crashes.track(&guest);
        if !self.keep(number, &lane_id, &input, &guest, &window) {
            window.close();
            self.parts.guests.remove(guest.id);
            return Err(swept());
        }
        guest.keep(self.watch_for_the_end(&guest, &lane_id, &input.task_id));
        self.parts.seeder.follow(&guest);

        self.parts
            .passkeys
            .mark_agent_control(Some(&input.project_id), Some(&input.task_id));
        self.parts
            .passkeys
            .arm(&guest, PasskeyGuardSurface::Lane)
            .await;
        if let Err(error) = load_lane_url(&guest, &input.url).await {
            if guest.is_destroyed() {
                // The load can end before anybody was told that the page did.
                self.page_ended(guest.id, &lane_id, &input.task_id);
                return Err(swept());
            }
            return Err(
                if self.destroy(&lane_id, PaneUnregisterReason::LaneDestroyed) {
                    // There is no page now, so the next one here is the user's.
                    self.forget_control(&input.project_id, &input.task_id);
                    did_not_load(&error)
                } else {
                    swept()
                },
            );
        }
        if !self.is_open(&lane_id) {
            return Err(swept());
        }
        self.parts.registry.register(RegisterSurface {
            owner_session_id: input.owner_session_id,
            task_id: input.task_id,
            project_id: Some(input.project_id),
            guest: guest.id,
            url: Some(input.url),
            handle: Some(lane_id.clone()),
            kind: Some(BrowserSurfaceKind::Lane),
            visibility: None,
        });
        // Another thread can have closed it since the last look, before there was an entry to take out.
        if !self.is_open(&lane_id) {
            self.parts
                .registry
                .unregister(&lane_id, PaneUnregisterReason::LaneDestroyed);
            return Err(swept());
        }
        self.announce();
        Ok(OpenedLane { lane_id, guest })
    }

    fn is_open(&self, lane_id: &str) -> bool {
        lock(&self.state)
            .lanes
            .iter()
            .any(|lane| lane.lane_id == lane_id)
    }

    /// Turns the reservation into a lane, unless somebody took it back while the window was made.
    fn keep(
        &self,
        number: u64,
        lane_id: &str,
        input: &OpenLane,
        guest: &Arc<Guest>,
        window: &Arc<dyn HiddenPage>,
    ) -> bool {
        let mut state = lock(&self.state);
        if !state.is_opening(number) {
            return false;
        }
        state.opening.retain(|opening| opening.number != number);
        state.lanes.push(Lane {
            lane_id: lane_id.to_owned(),
            owner: input.task_id.clone(),
            project_id: input.project_id.clone(),
            owner_session_id: input.owner_session_id.clone(),
            guest: Arc::clone(guest),
            window: Arc::clone(window),
            was_kept: false,
        });
        true
    }

    fn watch_for_the_end(
        self: &Arc<Self>,
        guest: &Guest,
        lane_id: &str,
        owner: &str,
    ) -> Subscription {
        let (lanes, id) = (Arc::downgrade(self), guest.id);
        let (lane_id, owner) = (lane_id.to_owned(), owner.to_owned());
        guest.page.on_gone(Box::new(move || {
            if let Some(lanes) = lanes.upgrade() {
                lanes.page_ended(id, &lane_id, &owner);
            }
        }))
    }

    fn page_ended(&self, guest: GuestId, lane_id: &str, owner: &str) {
        // Whoever closes a lane takes it off the list first.
        let closed_itself = lock(&self.state).take_lane(lane_id);
        let mut reason = PaneUnregisterReason::GuestDestroyed;
        if let Some(lane) = closed_itself {
            reason = PaneUnregisterReason::PageClosed;
            self.forget_control(&lane.project_id, owner);
            let listener = lock(&self.closed_itself).clone();
            if let Some(listener) = listener {
                guarded("[browser-lane] closed-itself listener", || listener(owner));
            }
        }
        self.parts.registry.unregister_guest(guest, reason);
        self.parts.guests.remove(guest);
        self.announce();
    }

    pub(crate) fn forget_control(&self, project: &str, owner: &str) {
        self.parts
            .passkeys
            .forget_agent_control(Some(project), owner);
    }

    /// Whether an agent had the owner's page since the user last pressed in it.
    pub(crate) fn is_under_agent_control(&self, project: &str, owner: &str) -> bool {
        self.parts
            .passkeys
            .is_under_agent_control(Some(project), owner)
    }

    /// Whether there was such a lane. The agent keeps its control, because a pane can take the page's place.
    pub fn destroy(&self, lane_id: &str, reason: PaneUnregisterReason) -> bool {
        let Some(lane) = lock(&self.state).take_lane(lane_id) else {
            return false;
        };
        self.parts.registry.unregister(lane_id, reason);
        lane.window.close();
        self.announce();
        true
    }

    /// Answers the ones it closed.
    fn destroy_where(
        &self,
        reason: PaneUnregisterReason,
        is_meant: impl Fn(&Lane) -> bool,
    ) -> Vec<Lane> {
        let mut meant = lock(&self.state).lanes.clone();
        meant.retain(|lane| is_meant(lane) && self.destroy(&lane.lane_id, reason));
        meant
    }

    /// The agent's session ended, and its control of the pages with it. Answers how many windows it closed.
    pub fn destroy_for_session(&self, session_id: &str) -> usize {
        let is_owner = |owner: &Option<String>| owner.as_deref() == Some(session_id);
        let opening: Vec<_> = {
            let mut state = lock(&self.state);
            let its = state
                .opening
                .extract_if(.., |opening| is_owner(&opening.owner_session_id));
            its.collect()
        };
        for opening in opening {
            self.forget_control(&opening.project_id, &opening.owner);
        }
        let closed = self.destroy_where(PaneUnregisterReason::LaneDestroyed, |lane| {
            is_owner(&lane.owner_session_id)
        });
        for lane in &closed {
            self.forget_control(&lane.project_id, &lane.owner);
        }
        closed.len()
    }

    /// Closes the owner's lane, also one that is only being made. Answers how many windows it closed.
    pub fn destroy_for_owner(&self, owner: &str, reason: PaneUnregisterReason) -> usize {
        lock(&self.state)
            .opening
            .retain(|opening| opening.owner != owner);
        self.destroy_where(reason, |lane| lane.owner == owner).len()
    }

    /// Closes every hidden window inside this call. One that fails keeps none of the others open.
    pub fn destroy_all(&self) {
        let (lanes, one_shots) = {
            let mut state = lock(&self.state);
            state.sweeps += 1;
            state.opening.clear();
            let lanes: Vec<_> = state
                .lanes
                .iter()
                .map(|lane| lane.lane_id.clone())
                .collect();
            (lanes, std::mem::take(&mut state.one_shots))
        };
        for lane_id in lanes {
            guarded("[browser-lane] closing a lane", || {
                self.destroy(&lane_id, PaneUnregisterReason::LaneDestroyed);
            });
        }
        for (_, window) in one_shots {
            guarded("[browser-lane] closing a snapshot page", || window.close());
        }
    }

    /// A page for one look. It is refused when all windows are closed while it is made.
    async fn one_shot(
        &self,
        request: HiddenPageRequest,
        sweeps: u64,
    ) -> Result<OneShot<'_>, OneShotError> {
        let jar = request.jar.clone();
        let window = self.parts.windows.open(request).await?;
        // On its own, so that the lock is not held while the page is added.
        let number = lock(&self.state).number();
        let shot = OneShot {
            lanes: self,
            number,
            guest: self
                .parts
                .guests
                .add(GuestKind::HiddenWindow, &jar, window.page()),
            window,
        };
        let mut state = lock(&self.state);
        if state.sweeps != sweeps {
            drop(state);
            return Err(RefusalError::new(CLOSING_WINDOWS).into());
        }
        state
            .one_shots
            .push((shot.number, Arc::clone(&shot.window)));
        drop(state);
        Ok(shot)
    }

    /// Runs `work` on a page in a window of its own, which closes after it. The page has the owner's sign-ins,
    /// and is on no list, so no agent can drive it and no pane replaces it.
    ///
    /// # Errors
    /// The work's own, or a refusal when the page does not load.
    pub async fn with_snapshot_page<Output, Failure, Work>(
        &self,
        input: SnapshotPage,
        work: impl FnOnce(Arc<Guest>) -> Work,
    ) -> Result<Output, Failure>
    where
        Failure: From<OneShotError>,
        Work: Future<Output = Result<Output, Failure>>,
    {
        let shot = self.snapshot(&input).await?;
        work(Arc::clone(&shot.guest)).await
    }

    async fn snapshot(&self, input: &SnapshotPage) -> Result<OneShot<'_>, OneShotError> {
        let sweeps = lock(&self.state).sweeps;
        let jar = browser_partition_for_owner(Some(&input.project_id), Some(&input.owner_key));
        let seeding = self
            .parts
            .seeder
            .sync_from_identity(&jar, Some(&input.project_id));
        // The page opens without the sign-ins when they take too long.
        let _ = tokio::time::timeout(JAR_SEED_TIMEOUT, seeding).await;
        if lock(&self.state).sweeps != sweeps {
            return Err(RefusalError::new(CLOSING_WINDOWS).into());
        }
        let request = HiddenPageRequest {
            purpose: HiddenPageUse::Snapshot,
            jar,
            size: ViewportSize {
                width: DEFAULT_LANE_WIDTH,
                height: DEFAULT_LANE_HEIGHT,
            },
        };
        let shot = self.one_shot(request, sweeps).await?;
        self.parts.reports.mark_browser_guest(shot.guest.id);
        self.parts.seeder.follow(&shot.guest);
        self.parts
            .passkeys
            .arm(&shot.guest, PasskeyGuardSurface::Lane)
            .await;
        if let Err(error) = load_lane_url(&shot.guest, &input.url).await {
            let message =
                "The page did not load. Check the address, or open it in the task's browser first.";
            return Err(RefusalError::with_cause(message, error).into());
        }
        if shot.guest.is_destroyed() {
            return Err(RefusalError::new(CLOSING_WINDOWS).into());
        }
        Ok(shot)
    }

    /// Runs `work` on the artifact viewer's page in a window of its own, which closes after it.
    ///
    /// # Errors
    /// The work's own, or the page's when it does not load.
    pub async fn with_artifact_still_page<Output, Failure, Work>(
        &self,
        input: ArtifactStill,
        work: impl FnOnce(StillPage) -> Work,
    ) -> Result<Output, Failure>
    where
        Failure: From<OneShotError>,
        Work: Future<Output = Result<Output, Failure>>,
    {
        let failed_frames = Arc::<Mutex<Vec<String>>>::default();
        // The frames stop being counted before the window closes.
        let (shot, _listening) = self.still(&input, &failed_frames).await?;
        work(StillPage {
            guest: Arc::clone(&shot.guest),
            window: Arc::clone(&shot.window),
            failed_frames,
        })
        .await
    }

    async fn still(
        &self,
        input: &ArtifactStill,
        failed_frames: &Arc<Mutex<Vec<String>>>,
    ) -> Result<(OneShot<'_>, Subscription), OneShotError> {
        let sweeps = lock(&self.state).sweeps;
        let request = HiddenPageRequest {
            purpose: HiddenPageUse::Still,
            jar: ARTIFACT_VIEWER_PARTITION.to_owned(),
            size: input.size,
        };
        let shot = self.one_shot(request, sweeps).await?;
        self.parts.reports.mark_artifact_viewer(shot.guest.id);
        let failed = Arc::clone(failed_frames);
        let listening = shot.window.on_frame_failed(Box::new(move |frame| {
            // A frame that goes to another page gives up the first one, which is no failure.
            let mut failed = lock(&failed);
            if frame.error != "net::ERR_ABORTED" && !failed.iter().any(|url| url == frame.url) {
                failed.push(frame.url.to_owned());
            }
        }));
        load_lane_url(&shot.guest, &input.url).await?;
        if shot.guest.is_destroyed() || lock(&self.state).sweeps != sweeps {
            return Err(RefusalError::new(CLOSING_WINDOWS).into());
        }
        Ok((shot, listening))
    }
}
