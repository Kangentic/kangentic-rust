//! The Browser panes that a page of the app shows. The original's is a `<webview>` in that page.
//!
//! What a pane tells comes on the threads of the link, in its order, and nothing here waits for the desk.
//!
//! A page of the original ends with the window it is in. Here the page of a task or a Command Terminal lives on when its
//! browser goes to a window of its own, or comes back from there. The page of the app that had it lets it go, and the next
//! one takes it over in [`ShownPanes::open`]. While an agent works in a page that no window shows, it stays as the agent's
//! hidden page ([`ShownPanes::keep_page`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use jiff::Timestamp;
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::renderer_classification::BROWSER_GUEST_RENDERER_NAME;
use kangentic_analytics::analytics::renderer_classification::RendererClassification;
use kangentic_artifacts::canvas::board_pick::ViewerPages;
use kangentic_artifacts::page::browser::PageFrames;
use kangentic_artifacts::page::live_link_guests::LiveLinkGuests;
use kangentic_artifacts::page::live_page::PageFrame;
use kangentic_browser_cdp::{CommandError, Subscription, WindowState};
use kangentic_browser_pane::{
    KeyPress, NavigationError, NavigationRequest, PaneEvent, PaneState, Place, PopupRequest, Rect,
};
use kangentic_browser_pane_link::window_of_page;
use kangentic_browser_sessions::cookies::jar_seeder::JarSeeder;
use kangentic_browser_sessions::drive::agent_input::AgentInputSignal;
use kangentic_browser_sessions::drive::passkeys::PasskeyGuard;
use kangentic_browser_sessions::drive::passkeys::PasskeyGuardSurface;
use kangentic_browser_sessions::lanes::LaneManager;
use kangentic_browser_sessions::lanes::hidden_pages::{FailedFrame, HiddenPage};
use kangentic_browser_sessions::lanes::{DEFAULT_LANE_HEIGHT, DEFAULT_LANE_WIDTH, KeptPage};
use kangentic_browser_sessions::pane::downloads::DownloadWindow;
use kangentic_browser_sessions::pane::pane_opener::PaneOpener;
use kangentic_browser_sessions::pane::pane_page::{PaneApp, PanePage};
use kangentic_browser_sessions::pane::pane_pages::PanePages;
use kangentic_browser_sessions::pane::pane_pages::{PageRequest, pixels};
use kangentic_browser_sessions::pane::pane_reasons::PaneReasons;
use kangentic_browser_sessions::pane::side_buttons::{PageInput, Side, hear_page_input};
use kangentic_browser_sessions::registry::PaneRegistry;
use kangentic_browser_sessions::registry::PaneUnregisterReason;
use kangentic_browser_sessions::registry::guest_stores::GuestCrashes;
use kangentic_browser_sessions::registry::guest_stores::{GuestId, ViewportSize};
use kangentic_browser_sessions::registry::guests::Guests;
use kangentic_browser_sessions::registry::guests::{Guest, GuestKind, GuestOwner, GuestPage};
use kangentic_ipc_handlers::browser::PagesAhead;
use kangentic_ipc_handlers::main_thread::MainThread;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::SenderPage;
use kangentic_shared_content::artifacts::viewer_protocol::ARTIFACT_VIEWER_PARTITION;
use kangentic_shared_domain::browser::is_design_agent_browser_owner;
use kangentic_shared_types::{BrowserDownloadDone, BrowserPaneVisibility, Number, ipc};
use kangentic_startup::windows::{
    GuestNews, GuestRules, PaneGuest, PaneHost, PointerInput, SideButton, guest_key,
    pane_start_address,
};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use super::popups::Popups;
use super::seat::Seat;
use super::windows::WindowsOfBrowser;
use kangentic_app_link::messages::MAIN_PAGE;
use kangentic_app_link::pane_messages::{OnPane, OpenPane, OpenedPane, PaneOwner, PaneTells};
use kangentic_window::desktop::PageNumbers;
use kangentic_window::link::WindowLink;
use kangentic_window::pushes::{Pushes, gone_word};
use kangentic_window_link::{WindowAct, WindowCall};

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing under these locks can be left half written.
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a page of the app needs of the rest to show a pane. The last two know the panes themselves, so they come after.
pub struct PartsOfPanes {
    pub pages: Arc<PanePages>,
    pub guests: Arc<Guests>,
    pub registry: Arc<PaneRegistry>,
    pub input: Arc<AgentInputSignal>,
    pub crashes: Arc<GuestCrashes>,
    pub passkeys: Arc<PasskeyGuard>,
    pub classes: Arc<RendererClassification>,
    pub seeder: Arc<JarSeeder>,
    pub reasons: Arc<PaneReasons>,
    pub windows: Arc<WindowsOfBrowser>,
    pub lanes: OnceLock<Arc<LaneManager>>,
    pub opener: OnceLock<Arc<PaneOpener>>,
}

/// The window of the app that a pane is in.
#[derive(Clone)]
pub struct HostWindow {
    pub link: WindowLink,
    pub pushes: Pushes,
    /// The number of its page. None is the main one.
    pub page: Option<u32>,
}

impl HostWindow {
    /// How a push names its page.
    fn listener(&self) -> u32 {
        self.page.unwrap_or(MAIN_PAGE)
    }
}

impl PaneHost for HostWindow {
    fn is_destroyed(&self) -> bool {
        self.link.standing(self.page).is_none()
    }

    fn send(&self, channel: &str, values: &[Value]) {
        self.pushes.send_to(self.listener(), channel, values);
    }
}

/// The original also draws the progress on the window's button of the taskbar.
impl DownloadWindow for HostWindow {
    fn is_destroyed(&self) -> bool {
        PaneHost::is_destroyed(self)
    }

    fn set_progress_bar(&self, progress: f64) {
        let page = self.page;
        self.link.tell(WindowCall::SetProgress { page, progress });
    }

    fn download_done(&self, done: BrowserDownloadDone) {
        self.send(ipc::BROWSER_DOWNLOAD_DONE, &[json!(done)]);
    }
}

/// One pane that a page of the app shows.
pub struct ShownPane {
    pub guest: Arc<Guest>,
    pub page: Arc<PanePage>,
    app: Arc<ShownApp>,
}

impl ShownPane {
    /// The number of its window's page. None is the main one.
    pub fn window(&self) -> Option<u32> {
        self.app.seat.window()
    }

    /// It shows nothing any more, and cannot go on elsewhere.
    fn has_ended(&self) -> bool {
        let state = self.page.pane().state();
        state.is_closed || state.is_crashed
    }

    /// The page took its element out, or went itself.
    pub fn close(&self) {
        // The pane tells nothing any more once it is closed from here.
        self.app.is_over();
        self.page.close();
    }
}

/// A page that an agent works in while no window shows it. It sits in the main window, where the hidden pages are.
struct PageOutOfSight {
    pane: Arc<ShownPane>,
    link: WindowLink,
    /// The last scale known. The app's window can go to another display.
    scale: Mutex<f64>,
    size: Mutex<ViewportSize>,
}

impl HiddenPage for PageOutOfSight {
    fn page(&self) -> Arc<dyn GuestPage> {
        Arc::clone(&self.pane.guest.page)
    }

    fn size(&self) -> ViewportSize {
        *held(&self.size)
    }

    fn resize(&self, size: ViewportSize) {
        *held(&self.size) = size;
        let scale = {
            let mut scale = held(&self.scale);
            if let Some(standing) = self.link.standing(None) {
                *scale = standing.scale;
            }
            *scale
        };
        drop(self.pane.page.pane().place(pixels(size, scale)));
    }

    fn close(&self) {
        // Else a page of the app has it again.
        if self.pane.app.seat.is_kept() {
            self.pane.close();
        }
    }

    /// Only a picture of an artifact asks for these.
    fn on_frame_failed(&self, _: Box<dyn Fn(FailedFrame<'_>) + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
}

/// The viewers in the app's windows, for a click on a board that names the element under it.
pub struct ViewersInWindows(pub Arc<ShownPanes>);

impl ViewerPages for ViewersInWindows {
    fn shown_in(&self, window_id: u32, page_id: i64) -> Option<Arc<dyn PageFrame>> {
        let pane = self.0.get(u32::try_from(page_id).ok()?)?;
        let is_there = match pane.window() {
            Some(window) => window == window_id,
            // The main window's page has a new number after each load, and is the one page that no other window has.
            None => !self.0.link.pages_beside().contains(&window_id),
        };
        if !is_there || pane.guest.is_destroyed() || !pane.guest.driver.attach() {
            return None;
        }
        let page = Arc::clone(&pane.guest.page);
        let url = page.url().unwrap_or_default();
        Some(PageFrames::new(page).main(url))
    }
}

/// `web-contents-created`, for each pane of a page.
pub struct ShownPanes {
    parts: Arc<PartsOfPanes>,
    pub live_links: Arc<LiveLinkGuests>,
    link: WindowLink,
    pushes: Pushes,
    runtime: Handle,
    popups: OnceLock<MainThread<Popups>>,
    panes: Mutex<HashMap<GuestId, Arc<ShownPane>>>,
    /// The panes that no page of the app has asked for yet.
    ahead: Mutex<Vec<PaneAhead>>,
    /// How many were made ahead so far.
    ahead_count: AtomicU64,
    expected: Mutex<Expected>,
    /// How often the page of each window left.
    left: Mutex<HashMap<Option<u32>, u64>>,
    me: Weak<Self>,
}

impl ShownPanes {
    pub fn new(
        parts: Arc<PartsOfPanes>,
        live_links: Arc<LiveLinkGuests>,
        (link, pushes): (WindowLink, Pushes),
        runtime: Handle,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            parts,
            live_links,
            link,
            pushes,
            runtime,
            popups: OnceLock::new(),
            panes: Mutex::default(),
            ahead: Mutex::default(),
            ahead_count: AtomicU64::new(0),
            expected: Mutex::default(),
            left: Mutex::default(),
            me: Weak::clone(me),
        })
    }

    /// The windows that the panes' pages open. They live on the desk.
    pub fn open_windows_with(&self, popups: MainThread<Popups>) {
        // There is one.
        let _ = self.popups.set(popups);
    }

    pub fn get(&self, guest: GuestId) -> Option<Arc<ShownPane>> {
        held(&self.panes).get(&guest).cloned()
    }

    /// `isAgentDriving`
    pub fn is_driven(&self, guest: GuestId) -> bool {
        self.parts.input.is_driving(guest)
    }

    /// Whether an agent works in the page, or has opened it and the user has not touched it since. The page of a Design
    /// agent is always the agent's.
    pub fn is_an_agents(&self, guest: GuestId) -> bool {
        self.is_driven(guest)
            || self.get(guest).is_some_and(|pane| {
                let owner = pane.app.owner();
                owner.is_some_and(|owner| is_design_agent_browser_owner(&owner.key))
                    || self.parts.passkeys.is_page_under_agent_control(&pane.guest)
            })
    }

    pub fn of_page(&self, window: Option<u32>, key: u64) -> Option<Arc<ShownPane>> {
        let panes = held(&self.panes);
        let mut panes = panes.values();
        panes
            .find(|pane| pane.app.seat.is_held_by(window, key))
            .cloned()
    }

    /// The page of this window is gone, or loads again.
    pub fn page_left(&self, window: Option<u32>) {
        // First, for a pane that is not among the others yet.
        *held(&self.left).entry(window).or_default() += 1;
        held(&self.expected).page_left(window);
        while let Some(ahead) = self.take_ahead(|ahead| ahead.window == window) {
            self.give_up(ahead);
        }
        let gone: Vec<_> = {
            let panes = held(&self.panes);
            let of_page = panes
                .values()
                .filter(|pane| pane.window() == window && !pane.app.seat.is_free());
            of_page.cloned().collect()
        };
        for pane in gone {
            // A window beside the main one that closes gives its owner's page back to the task. The window's program has
            // brought it to the main window before (`last_word.rs`).
            if window.is_some() && self.is_owned(&pane) {
                self.let_go(
                    &pane,
                    window,
                    BACK_STAYS,
                    PaneUnregisterReason::GuestDestroyed,
                );
            } else {
                pane.close();
            }
        }
    }

    /// Whether another page of the app may take it over. One that a person closed has left the registry first. One that an
    /// agent closes is still there, marked, and the agent waits until it has gone. And one that crashed ends as in the
    /// original, so that the owner's next page is a new one.
    fn is_owned(&self, pane: &ShownPane) -> bool {
        let (registry, guest) = (&self.parts.registry, pane.guest.id);
        pane.app.owner().is_some()
            && !pane.guest.is_destroyed()
            && !pane.has_ended()
            && registry.by_guest(guest).is_some()
            && !registry.is_closing(guest)
    }

    /// A page of this owner that nobody can take over any more, because it crashed while nobody had it. A new one takes
    /// its place now, so the agent needs no other.
    fn close_left_behind(&self, owner: &PaneOwner) {
        let left: Vec<_> = held(&self.panes)
            .values()
            .filter(|pane| pane.app.owner() == Some(owner) && pane.app.seat.is_let_go())
            .cloned()
            .collect();
        for pane in left {
            let registry = &self.parts.registry;
            if let Some(entry) = registry.by_guest(pane.guest.id) {
                registry.mark_deliberate_close(&[&entry.session_id]);
            }
            registry.unregister_guest(pane.guest.id, PaneUnregisterReason::GuestDestroyed);
            pane.close();
        }
    }

    /// Hides it and keeps it for the owner's next window. When none comes, it ends as it does in the original. Nothing
    /// happens when another window than this one has it by now.
    fn let_go(
        &self,
        pane: &ShownPane,
        window: Option<u32>,
        stays: Duration,
        reason: PaneUnregisterReason,
    ) {
        let Some(time) = pane.app.seat.let_go(window) else {
            return;
        };
        let guest = pane.guest.id;
        drop(pane.page.pane().hide());
        self.parts
            .registry
            .set_visibility(guest, BrowserPaneVisibility::Hidden);
        let panes = Weak::clone(&self.me);
        self.runtime.spawn(async move {
            tokio::time::sleep(stays).await;
            let Some(panes) = panes.upgrade() else { return };
            if let Some(pane) = panes.get(guest).filter(|pane| pane.app.seat.give_up(time)) {
                // An agent that goes on keeps the page inside this call.
                panes.parts.registry.unregister_guest(guest, reason);
                if pane.app.seat.is_leaving() {
                    pane.close();
                }
            }
        });
    }

    /// The page of this window takes the pane of this guest out. True when the page lives on all the same: another window
    /// has it already, or is about to.
    pub fn lives_on(&self, window: Option<u32>, guest: GuestId) -> bool {
        let Some(pane) = self.get(guest) else {
            return false;
        };
        if pane.window() != window || pane.app.seat.is_free() {
            return true;
        }
        let others = |owner| self.parts.windows.pages_of(owner);
        let goes_out = self.is_owned(&pane)
            && pane
                .app
                .owner()
                .is_some_and(|owner| others(owner).into_iter().any(|page| Some(page) != window));
        if goes_out {
            self.let_go(
                &pane,
                window,
                OUT_STAYS,
                PaneUnregisterReason::RendererUnmount,
            );
        }
        goes_out
    }

    /// The page of a pane that goes although an agent works in it stays, hidden in the main window, with the size of a
    /// hidden page. None for one that has to end with its pane.
    pub fn keep_page(&self, guest: GuestId) -> Option<KeptPage> {
        let pane = self.get(guest)?;
        let can_go_on =
            pane.app.owner().is_some() && !pane.guest.is_destroyed() && !pane.has_ended();
        let scale = self.link.standing(None)?.scale;
        if !can_go_on || !pane.app.seat.keep() {
            return None;
        }
        if let Some(popups) = self.popups.get() {
            // The windows it opened go, as they do with a pane.
            popups.tell(move |popups| popups.pane_closed(guest));
        }
        let size = ViewportSize {
            width: DEFAULT_LANE_WIDTH,
            height: DEFAULT_LANE_HEIGHT,
        };
        let place = Place {
            window: window_of_page(None),
            bounds: pixels(size, scale),
            is_shown: false,
        };
        drop(pane.page.pane().move_to(place));
        Some(KeptPage {
            guest: Arc::clone(&pane.guest),
            window: Arc::new(PageOutOfSight {
                pane,
                link: self.link.clone(),
                scale: Mutex::new(scale),
                size: Mutex::new(size),
            }),
        })
    }

    /// Gives the page that asks the pane its owner has already. None when there is none. While it was on its way it can
    /// have ended, or gone to another page, so whoever gets it looks who has it.
    async fn take_over(&self, window: Option<u32>, asked: &OpenPane) -> Option<Arc<ShownPane>> {
        let owner = asked.owner.as_ref()?;
        // A window of the owner can ask before the page that has the pane has let go.
        let is_own = window.is_some_and(|page| self.parts.windows.pages_of(owner).contains(&page));
        // And the task's window can ask before the desk has heard that the one which has the pane is closed.
        let has_closed = |its: Option<u32>| its.is_some() && self.link.standing(its).is_none();
        let pane = {
            let panes = held(&self.panes);
            let mut its = panes.values().filter(|pane| {
                pane.app.owner() == Some(owner) && pane.guest.jar == asked.partition && {
                    let seat = &pane.app.seat;
                    let its = seat.window();
                    seat.is_free() || (its != window && (is_own || has_closed(its)))
                }
            });
            its.find(|pane| !pane.has_ended()).cloned()
        }?;
        if !self.is_owned(&pane) || !pane.app.seat.take(window, asked.key) {
            return None;
        }
        self.parts.registry.move_page(&pane.guest).await;
        let is_ours = || pane.app.seat.is_held_by(window, asked.key);
        if !is_ours() {
            return Some(pane);
        }
        // The window's program keeps the size it had, so that the page is not laid out for a moment in none.
        let place = Place {
            window: window_of_page(window),
            bounds: Rect::default(),
            is_shown: false,
        };
        if let Err(error) = pane.page.pane().move_to(place).await {
            tracing::warn!("[browser-pane] a page could not go to another window: {error}");
            if is_ours() {
                pane.close();
            }
        }
        Some(pane)
    }

    fn times_left(&self, window: Option<u32>) -> u64 {
        held(&self.left).get(&window).copied().unwrap_or_default()
    }

    pub fn host_of(&self, window: Option<u32>) -> HostWindow {
        HostWindow {
            link: self.link.clone(),
            pushes: self.pushes.clone(),
            page: window,
        }
    }

    /// A blank page of this jar in the window of the page that asks.
    async fn blank(&self, window: Option<u32>, partition: &str) -> Result<BlankPane, CommandError> {
        let app = Arc::new(ShownApp {
            panes: Weak::clone(&self.me),
            seat: Arc::new(Seat::new(self.host_of(window))),
            has_document: AtomicBool::new(false),
            asked: OnceLock::new(),
            there: OnceLock::new(),
            is_over: AtomicBool::new(false),
        });
        let request = PageRequest {
            jar: partition.to_owned(),
            place: Place {
                window: window_of_page(window),
                bounds: Rect::default(),
                is_shown: false,
            },
            app: Arc::clone(&app) as Arc<dyn PaneApp>,
        };
        let page = self.parts.pages.open(request).await?;
        Ok((app, page))
    }

    /// Makes the pane that a page of the app is about to ask for, with [`ShownPanes::open`]. The page first waits for the
    /// project's sign-ins, and making a pane takes the browser longer than that. The sign-ins also reach the jar through it.
    fn open_ahead(&self, window: Option<u32>, partition: &str) {
        let mut ahead = held(&self.ahead);
        if ahead.iter().any(|ahead| ahead.is_for(window, partition)) {
            return;
        }
        let (Some(panes), Ok(coming)) = (
            self.me.upgrade(),
            self.parts.pages.page_is_coming(partition),
        ) else {
            return;
        };
        let number = self.ahead_count.fetch_add(1, Ordering::Relaxed);
        let jar = partition.to_owned();
        let making = self.runtime.spawn(async move {
            // One that fails is made again when it is asked for, and says then what is wrong.
            let made = panes.blank(window, &jar).await.ok()?;
            drop(coming);
            Some(made)
        });
        ahead.push(PaneAhead {
            number,
            window,
            partition: partition.to_owned(),
            making,
        });
        drop(ahead);
        let panes = Weak::clone(&self.me);
        self.runtime.spawn(async move {
            tokio::time::sleep(AHEAD_STAYS).await;
            if let Some(panes) = panes.upgrade()
                && let Some(ahead) =
                    panes.take_ahead(|ahead| ahead.number == number && !panes.is_expected(ahead))
            {
                panes.give_up(ahead);
            }
        });
    }

    /// A page of the app shows what a pane of this jar is opened from. One is there from then on, until that is over.
    pub fn expect(&self, window: Option<u32>, partition: String, is_expected: bool) {
        let jar = (window, partition);
        held(&self.expected).note(&jar, is_expected);
        let panes = Weak::clone(&self.me);
        self.runtime.spawn(async move {
            // The page draws first. And what is gone from it can come back, or it goes because a pane is opened from it.
            tokio::time::sleep(if is_expected {
                AFTER_DRAWING
            } else {
                AHEAD_STAYS
            })
            .await;
            let Some(panes) = panes.upgrade() else { return };
            if held(&panes.expected).has(&jar) {
                panes.open_ahead(jar.0, &jar.1);
            } else if let Some(ahead) = panes.take_ahead(|ahead| ahead.is_for(jar.0, &jar.1)) {
                panes.give_up(ahead);
            }
        });
    }

    fn is_expected(&self, ahead: &PaneAhead) -> bool {
        held(&self.expected).has(&(ahead.window, ahead.partition.clone()))
    }

    fn take_ahead(&self, is_it: impl Fn(&PaneAhead) -> bool) -> Option<PaneAhead> {
        let mut ahead = held(&self.ahead);
        let at = ahead.iter().position(is_it)?;
        Some(ahead.remove(at))
    }

    /// Nobody wants it any more.
    fn give_up(&self, ahead: PaneAhead) {
        let panes = Weak::clone(&self.me);
        self.runtime.spawn(async move {
            let Ok(Some((_, page))) = ahead.making.await else {
                return;
            };
            page.close();
            let Some(parts) = panes.upgrade().map(|panes| Arc::clone(&panes.parts)) else {
                return;
            };
            let guests = parts.guests.all_live();
            if !guests.iter().any(|guest| guest.jar == ahead.partition) {
                parts.seeder.nobody_used(&ahead.partition);
            }
        });
    }

    /// Opens a page in the window of the page that asks, and starts to load its address. The page has brought the
    /// project's sign-ins to the jar before it asks.
    pub async fn open(
        &self,
        window: Option<u32>,
        asked: OpenPane,
    ) -> Result<OpenedPane, CommandError> {
        let times_left = self.times_left(window);
        let taken = self.take_over(window, &asked).await;
        if let Some(pane) = &taken
            && (self.link.standing(window).is_none() || self.times_left(window) != times_left)
        {
            // The window went, or its page did, while the pane was on its way to it.
            self.let_go(
                pane,
                window,
                BACK_STAYS,
                PaneUnregisterReason::GuestDestroyed,
            );
            return Err(CommandError::new("Object has been destroyed"));
        }
        if let Some(pane) = taken.filter(|pane| pane.app.seat.is_held_by(window, asked.key)) {
            if let Some(ahead) = self.take_ahead(|ahead| ahead.is_for(window, &asked.partition)) {
                self.give_up(ahead);
            }
            tracing::info!(
                "[browser-pane] a page lives on in another window wc={}",
                pane.guest.id
            );
            let address = pane_start_address(&asked.src);
            let is_leaving = asked.loads_src && !is_in_page(&pane.app.state().url, address);
            if asked.loads_src {
                drop(pane.page.load(address));
            }
            pane.app.tell_all(is_leaving);
            return Ok(OpenedPane {
                guest: pane.guest.id,
                pane: pane.page.pane().number(),
                zoom: Some(pane.app.state().zoom),
            });
        }
        if let Some(owner) = &asked.owner {
            self.close_left_behind(owner);
        }
        let made = match self.take_ahead(|ahead| ahead.is_for(window, &asked.partition)) {
            Some(ahead) => ahead.making.await.ok().flatten(),
            None => None,
        };
        let is_of_use = |(_, page): &BlankPane| {
            let state = page.pane().state();
            !state.is_closed && !state.is_crashed
        };
        let (app, page) = match made.filter(is_of_use) {
            Some(made) => made,
            None => self.blank(window, &asked.partition).await?,
        };
        let owner = asked
            .owner
            .as_ref()
            .map(|owner| GuestOwner::new(&owner.project_id, &owner.key));
        // Set once, here.
        let _ = app.asked.set(AskedFor {
            owner: asked.owner,
            allows_popups: asked.allows_popups,
        });
        app.seat.take(window, asked.key);
        let guest = self.parts.guests.add(
            GuestKind::Pane,
            &asked.partition,
            Arc::clone(&page) as Arc<dyn kangentic_browser_sessions::registry::guests::GuestPage>,
        );
        self.parts.seeder.follow(&guest);
        if let Some(owner) = owner {
            guest.bind_owner(owner);
        }
        // Before its first load, or a sign-in page asks the person for a passkey in the middle of an agent's work.
        if self.parts.passkeys.is_page_under_agent_control(&guest) {
            self.parts
                .passkeys
                .arm(&guest, PasskeyGuardSurface::Created)
                .await;
        }
        let rules = GuestRules::new(
            Arc::new(GuestOfApp {
                guest: Arc::clone(&guest),
                seat: Arc::clone(&app.seat),
                panes: Weak::clone(&self.me),
            }),
            Platform::current(),
            asked.partition == ARTIFACT_VIEWER_PARTITION,
        );
        let opened = OpenedPane {
            guest: guest.id,
            pane: page.pane().number(),
            zoom: None,
        };
        let shown = Arc::new(ShownPane {
            guest: Arc::clone(&guest),
            page: Arc::clone(&page),
            app: Arc::clone(&app),
        });
        held(&self.panes).insert(guest.id, Arc::clone(&shown));
        // Set once, here. A page that ends from now on is taken out of the list again.
        let _ = app.there.set(There {
            rules,
            page: Arc::downgrade(&page),
            guest: guest.id,
        });
        if self.link.standing(window).is_none()
            || self.times_left(window) != times_left
            || page.pane().state().is_closed
        {
            // The window went, or its page did, while the browser made this one.
            shown.close();
            return Err(CommandError::new("Object has been destroyed"));
        }
        if asked.hears_frames {
            hear_frames(&page, &shown.app, &self.runtime);
        }
        let hears = Arc::downgrade(&shown.app);
        let heard = hear_page_input(&**page.pane(), move |input| {
            let Some(app) = hears.upgrade() else {
                return false;
            };
            app.page_input(input);
            true
        });
        self.runtime.spawn(heard);
        drop(page.load(pane_start_address(&asked.src)));
        Ok(opened)
    }
}

/// Whether a page at `now` only goes to another place in itself for `next`, and tells of no new document.
fn is_in_page(now: &str, next: &str) -> bool {
    let page = next.split_once('#').map(|(page, _)| page);
    page.is_some() && now.split('#').next() == page
}

/// `did-frame-navigate`. The pane itself only tells where the whole page goes. A frame of another site has a process of
/// its own, and is not heard.
fn hear_frames(page: &Arc<PanePage>, app: &Arc<ShownApp>, runtime: &Handle) {
    let events = page.pane().events(&["Page.frameNavigated"]);
    // It fails only for a page that is gone, and that one tells of no frame.
    drop(page.pane().send(None, "Page.enable", json!({})));
    let app = Arc::downgrade(app);
    runtime.spawn(async move {
        // A page that is gone has none.
        let Ok(mut events) = events.await else { return };
        while let Some(event) = events.recv().await {
            let Some(app) = app.upgrade() else { break };
            let is_main_frame = Some(event.params.pointer("/frame/parentId").is_none());
            app.tell(PaneTells::DidFrameNavigate { is_main_frame });
        }
    });
}

/// What a shown page has once it is made.
struct There {
    rules: GuestRules,
    page: Weak<PanePage>,
    guest: GuestId,
}

/// How long a pane made ahead waits to be asked for. The page of the app waits 3 s for the sign-ins at most.
const AHEAD_STAYS: Duration = Duration::from_secs(10);

/// How long a page has to draw what a pane is opened from, before one is made ahead.
const AFTER_DRAWING: Duration = Duration::from_millis(200);

/// How long a page waits for its owner's own window, which has to be made and to load the app's page.
const OUT_STAYS: Duration = Duration::from_secs(20);

/// How long a page whose window closed waits for the pane in the task's window, which draws at once.
const BACK_STAYS: Duration = Duration::from_secs(3);

type BlankPane = (Arc<ShownApp>, Arc<PanePage>);

/// The window of a page and the jar of a pane in it.
type JarInWindow = (Option<u32>, String);

/// How often the pages show what a pane is opened from. Two lists of one window can show it at once.
#[derive(Default)]
struct Expected(HashMap<JarInWindow, usize>);

impl Expected {
    fn note(&mut self, jar: &JarInWindow, is_expected: bool) {
        let times = self.0.remove(jar).unwrap_or_default();
        let times = if is_expected {
            times + 1
        } else {
            times.saturating_sub(1)
        };
        if times > 0 {
            self.0.insert(jar.clone(), times);
        }
    }

    fn has(&self, jar: &JarInWindow) -> bool {
        self.0.contains_key(jar)
    }

    fn page_left(&mut self, window: Option<u32>) {
        self.0.retain(|(of, _), _| *of != window);
    }
}

struct PaneAhead {
    number: u64,
    window: Option<u32>,
    partition: String,
    making: JoinHandle<Option<BlankPane>>,
}

impl PaneAhead {
    fn is_for(&self, window: Option<u32>, partition: &str) -> bool {
        self.window == window && self.partition == partition
    }
}

/// The pages of the app that are about to show a pane.
pub struct PanesAhead {
    pub panes: Arc<ShownPanes>,
    pub numbers: PageNumbers,
}

impl PagesAhead for PanesAhead {
    fn open_ahead(&self, page: SenderPage, partition: &str) {
        let main = self.numbers.main.load(Ordering::Relaxed);
        self.panes
            .open_ahead((page.id != main).then_some(page.id), partition);
    }

    fn lives_on(&self, page: SenderPage, guest: GuestId) -> bool {
        let main = self.numbers.main.load(Ordering::Relaxed);
        self.panes
            .lives_on((page.id != main).then_some(page.id), guest)
    }
}

/// What the page of the app said of its pane.
struct AskedFor {
    owner: Option<PaneOwner>,
    allows_popups: bool,
}

/// The app around one shown page.
struct ShownApp {
    panes: Weak<ShownPanes>,
    seat: Arc<Seat>,
    /// The page has had its `dom-ready` since it last went somewhere.
    has_document: AtomicBool,
    /// Empty until a page of the app asks for the pane. Until then there is nobody to tell.
    asked: OnceLock<AskedFor>,
    there: OnceLock<There>,
    is_over: AtomicBool,
}

/// Chromium's numbers for why a page did not load. None for one that something else took over from.
const fn load_error(error: NavigationError) -> Option<i32> {
    match error {
        NavigationError::Canceled => None,
        NavigationError::HostNotFound => Some(-105),
        NavigationError::CannotConnect => Some(-102),
        NavigationError::ConnectionLost => Some(-101),
        NavigationError::TimedOut => Some(-118),
        NavigationError::BadCertificate => Some(-202),
        NavigationError::SignInRequired => Some(-338),
        NavigationError::Other => Some(-2),
    }
}

/// What the page of the app hears of an event, by the rules of the original's element. One event can be two of its.
fn told(event: &PaneEvent) -> Vec<PaneTells> {
    match event {
        PaneEvent::DomReady => vec![PaneTells::DomReady],
        PaneEvent::NavigationCommitted {
            is_error_page: false,
            ..
        } => vec![PaneTells::DidNavigate],
        PaneEvent::AddressChanged { .. } => vec![PaneTells::DidNavigateInPage {
            is_main_frame: Some(true),
        }],
        PaneEvent::NavigationFinished {
            error,
            still_loading,
            ..
        } => {
            let failed = error
                .and_then(load_error)
                .map(|code| PaneTells::DidFailLoad {
                    code: Some(code),
                    is_main_frame: Some(true),
                });
            let stopped = (!still_loading).then_some(PaneTells::DidStopLoading);
            failed.into_iter().chain(stopped).collect()
        }
        PaneEvent::HistoryChanged { .. } => vec![PaneTells::HistoryChanged],
        PaneEvent::ProcessFailed(failure) => {
            let gone = gone_word(failure).map(|reason| PaneTells::RenderProcessGone {
                reason: Some(reason.to_owned()),
            });
            gone.into_iter().collect()
        }
        PaneEvent::CloseRequested => vec![PaneTells::Close],
        PaneEvent::Closed => vec![PaneTells::Destroyed],
        PaneEvent::Focused => vec![PaneTells::Focus],
        PaneEvent::Blurred => vec![PaneTells::Blur],
        PaneEvent::TabbedOut { backward } => vec![PaneTells::TabbedOut {
            backward: *backward,
        }],
        _ => Vec::new(),
    }
}

/// Whether the page of the app acts on it. A Tab of an agent that leaves the pane's page stops there, because no agent
/// takes the keyboard from where a person types.
fn is_for_the_app(event: &PaneEvent, is_driven: bool) -> bool {
    !(is_driven && matches!(event, PaneEvent::TabbedOut { .. }))
}

/// Whether a box over the page is for a person to answer. A page has no visibility before its first load is registered.
pub fn is_for_a_person(
    has_page: bool,
    visibility: Option<BrowserPaneVisibility>,
    is_an_agents: bool,
) -> bool {
    has_page && visibility.is_none_or(|is| is == BrowserPaneVisibility::Showing) && !is_an_agents
}

impl ShownApp {
    fn is_driven(&self) -> bool {
        let there = self.there.get().zip(self.panes.upgrade());
        there.is_some_and(|(there, panes)| panes.is_driven(there.guest))
    }

    fn state(&self) -> PaneState {
        let page = self.there.get().and_then(|there| there.page.upgrade());
        page.map(|page| page.pane().state()).unwrap_or_default()
    }

    fn owner(&self) -> Option<&PaneOwner> {
        self.asked.get()?.owner.as_ref()
    }

    /// What a page of the app has missed that takes the pane over. One that `is_leaving` for another address tells the
    /// rest by itself.
    fn tell_all(&self, is_leaving: bool) {
        if !is_leaving && self.has_document.load(Ordering::SeqCst) {
            self.tell(PaneTells::DomReady);
        }
        self.tell(PaneTells::DidNavigate);
        let state = self.state();
        if !is_leaving && !state.is_loading {
            self.tell(PaneTells::DidStopLoading);
        }
        if let Some(there) = self.there.get() {
            let news = [json!(Number::new(state.zoom)), json!(there.guest)];
            self.seat.host().send(ipc::BROWSER_ZOOM_CHANGED, &news);
        }
    }

    fn tell(&self, event: PaneTells) {
        let Some(key) = self.seat.key() else { return };
        let state = self.state();
        let told = OnPane {
            key,
            event,
            url: Some(state.url),
            can_go_back: state.can_go_back,
            can_go_forward: state.can_go_forward,
        };
        let host = self.seat.host();
        host.pushes.send_push_to(host.listener(), &told);
    }

    /// `input-event`
    fn page_input(&self, input: PageInput) {
        let input = match input {
            PageInput::Any => PointerInput::Down(None),
            PageInput::Side(press) => {
                let button = Some(match press.side {
                    Side::Back => SideButton::Back,
                    Side::Forward => SideButton::Forward,
                });
                if press.is_down {
                    PointerInput::Down(button)
                } else {
                    PointerInput::Up(button)
                }
            }
        };
        if let Some(there) = self.there.get() {
            there.rules.pointer(input);
        }
    }

    /// `window.close()` in a page that no window shows. There is no element that goes with it.
    fn close_by_itself(&self) {
        let Some((there, panes)) = self.there.get().zip(self.panes.upgrade()) else {
            return;
        };
        let guest = there.guest;
        // Not inside the browser's own call.
        panes.runtime.clone().spawn(async move {
            let closed = PaneUnregisterReason::PageClosed;
            panes.parts.registry.unregister_guest(guest, closed);
            if let Some(pane) = panes.get(guest) {
                pane.close();
            }
        });
    }

    /// Everything that knows the page forgets it. It does that once, however the page went.
    fn is_over(&self) {
        // Without it there is nothing to forget yet, and whoever makes the page looks whether it is closed.
        let Some(there) = self.there.get() else {
            return;
        };
        if self.is_over.swap(true, Ordering::SeqCst) {
            return;
        }
        self.seat.is_over();
        // It takes the page out of the registry, and reads there where it was.
        there.rules.destroyed();
        if let Some(panes) = self.panes.upgrade() {
            held(&panes.panes).remove(&there.guest);
            panes.parts.guests.remove(there.guest);
            if let Some(popups) = panes.popups.get() {
                let guest = there.guest;
                popups.tell(move |popups| popups.pane_closed(guest));
            }
        }
    }
}

impl PaneApp for ShownApp {
    fn event(&self, event: &PaneEvent) {
        if *event == PaneEvent::Closed {
            self.tell(PaneTells::Destroyed);
            self.is_over();
            return;
        }
        if let PaneEvent::ProcessFailed(failure) = event {
            let class = self.there.get().zip(self.panes.upgrade());
            let class = class.and_then(|(there, panes)| {
                let classes = &panes.parts.classes;
                classes.renderer_name(Some(there.guest), None)
            });
            let whose = class.unwrap_or(BROWSER_GUEST_RENDERER_NAME);
            self.seat
                .host()
                .pushes
                .page_failed(whose, failure, &self.state().url);
        }
        if *event == PaneEvent::CloseRequested && self.seat.is_kept() {
            self.close_by_itself();
            return;
        }
        match event {
            PaneEvent::NavigationCommitted { .. } => {
                self.has_document.store(false, Ordering::SeqCst)
            }
            PaneEvent::DomReady => self.has_document.store(true, Ordering::SeqCst),
            // Or a page of the app that takes it over in this moment would hear of the document after the crash.
            PaneEvent::ProcessFailed(failure) if gone_word(failure).is_some() => {
                self.has_document.store(false, Ordering::SeqCst)
            }
            _ => {}
        }
        if let Some(there) = self.there.get() {
            there.rules.pane_event(event);
        }
        if !is_for_the_app(event, self.is_driven()) {
            return;
        }
        if matches!(event, PaneEvent::TabbedOut { .. }) && !self.seat.is_kept() {
            self.take_keyboard();
        }
        for event in told(event) {
            self.tell(event);
        }
    }

    fn navigation(&self, request: &NavigationRequest) -> bool {
        match self.there.get() {
            // The app itself opens the blank page, which no page may.
            Some(there)
                if request.is_user_initiated
                    || !request.url.eq_ignore_ascii_case("about:blank") =>
            {
                there.rules.may_navigate(&request.url)
            }
            _ => request.is_web_page(),
        }
    }

    fn popup(&self, request: PopupRequest) {
        if !self.asked.get().is_some_and(|asked| asked.allows_popups) {
            return;
        }
        let Some((there, panes)) = self.there.get().zip(self.panes.upgrade()) else {
            return;
        };
        if let Some(popups) = panes.popups.get() {
            let guest = there.guest;
            if self.seat.is_kept() {
                popups.tell(move |popups| popups.open_outside(request.url.clone()));
            } else {
                popups.tell(move |popups| popups.asked(guest, request));
            }
        }
    }

    fn key(&self, key: &KeyPress) -> bool {
        let there = self.there.get();
        there.is_some_and(|there| there.rules.takes_key(&guest_key(key)))
    }

    fn has_host(&self) -> bool {
        !self.seat.is_kept()
    }

    fn person_is_there(&self) -> bool {
        let Some((there, panes)) = self.there.get().zip(self.panes.upgrade()) else {
            return false;
        };
        let entry = panes.parts.registry.by_guest(there.guest);
        is_for_a_person(
            self.seat.key().is_some(),
            entry.map(|entry| entry.visibility),
            panes.is_an_agents(there.guest),
        )
    }

    fn window(&self) -> Option<WindowState> {
        if self.seat.is_kept() {
            return Some(WindowState {
                minimized: false,
                visible: false,
            });
        }
        let host = self.seat.host();
        let standing = host.link.standing(host.page)?;
        Some(WindowState {
            minimized: standing.minimized,
            visible: true,
        })
    }

    fn download_window(&self) -> Option<Arc<dyn DownloadWindow>> {
        (!self.seat.is_kept()).then(|| Arc::new(self.seat.host()) as Arc<dyn DownloadWindow>)
    }

    fn take_keyboard(&self) {
        let host = self.seat.host();
        let (page, act) = (host.page, WindowAct::FocusPage);
        host.link.tell(WindowCall::OnWindow { page, act });
    }
}

/// What the app keeps about the page of one pane.
struct GuestOfApp {
    guest: Arc<Guest>,
    seat: Arc<Seat>,
    panes: Weak<ShownPanes>,
}

impl GuestOfApp {
    /// None once the core ends.
    fn parts(&self) -> Option<Arc<PartsOfPanes>> {
        Some(Arc::clone(&self.panes.upgrade()?.parts))
    }
}

impl PaneGuest for GuestOfApp {
    fn id(&self) -> GuestId {
        self.guest.id
    }

    fn host(&self) -> Option<Arc<dyn PaneHost>> {
        (!self.seat.is_kept()).then(|| Arc::new(self.seat.host()) as Arc<dyn PaneHost>)
    }

    fn now(&self) -> i64 {
        Timestamp::now().as_millisecond()
    }

    fn mark_browser_guest(&self) {
        if let Some(parts) = self.parts() {
            parts.classes.mark_browser_guest(self.guest.id);
        }
    }

    fn mark_artifact_viewer(&self) {
        if let Some(parts) = self.parts() {
            parts.classes.mark_artifact_viewer(self.guest.id);
        }
    }

    fn track_crash(&self) {
        if let Some(parts) = self.parts() {
            parts.crashes.track(&self.guest);
        }
    }

    fn is_under_agent_control(&self) -> bool {
        self.parts()
            .is_some_and(|parts| parts.passkeys.is_page_under_agent_control(&self.guest))
    }

    /// It is done already, because the first load has to wait for it.
    fn arm_passkeys(&self) {}

    fn release_agent_control(&self) {
        if let Some(parts) = self.parts() {
            parts.passkeys.release_agent_control(&self.guest);
        }
    }

    fn is_agent_driving(&self) -> bool {
        self.parts()
            .is_some_and(|parts| parts.input.is_driving(self.guest.id))
    }

    fn is_live_link(&self) -> bool {
        let panes = self.panes.upgrade();
        panes.is_some_and(|panes| panes.live_links.contains(self.guest.id))
    }

    fn zoom_factor(&self) -> f64 {
        self.guest.page.zoom_factor()
    }

    fn set_zoom_factor(&self, factor: f64) {
        self.guest.page.set_zoom_factor(factor);
    }

    fn reload(&self) {
        // It fails only for a page that is gone.
        let _ = self.guest.page.reload();
    }

    fn update_url(&self, url: &str) {
        if let Some(parts) = self.parts() {
            parts.registry.update_url(self.guest.id, url);
        }
    }

    fn retire_page_that_closed_itself(&self) {
        let Some(panes) = self.panes.upgrade() else {
            return;
        };
        let guest = self.guest.id;
        // Not inside the browser's own call.
        panes.runtime.clone().spawn(async move {
            if let Some(opener) = panes.parts.opener.get() {
                opener.retire_page_that_closed_itself(guest);
            }
        });
    }

    fn forget(&self) {
        let Some(panes) = self.panes.upgrade() else {
            return;
        };
        let gone = PaneUnregisterReason::GuestDestroyed;
        panes.parts.registry.unregister_guest(self.guest.id, gone);
        panes.live_links.forget(self.guest.id);
    }
}

/// Which window hears of a page.
pub struct NewsOfGuests(pub Weak<ShownPanes>);

impl GuestNews for NewsOfGuests {
    fn is_destroyed(&self, guest: GuestId) -> bool {
        let guest = self
            .0
            .upgrade()
            .and_then(|panes| panes.parts.guests.live(guest));
        guest.is_none()
    }

    fn host(&self, guest: GuestId) -> Option<Arc<dyn PaneHost>> {
        let panes = self.0.upgrade()?;
        let pane = panes.get(guest).filter(|pane| !pane.app.seat.is_kept())?;
        Some(Arc::new(panes.host_of(pane.window())))
    }

    fn announce_lane_drive(&self, guest: GuestId) {
        if let Some(lanes) = self
            .0
            .upgrade()
            .and_then(|panes| panes.parts.lanes.get().cloned())
        {
            lanes.announce_drive(guest);
        }
    }

    fn agent_input_reason(&self, guest: GuestId, is_active: bool) -> Option<String> {
        let parts = Arc::clone(&self.0.upgrade()?.parts);
        parts
            .reasons
            .agent_input_reason(&parts.registry, guest, is_active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_of_an_agent_does_not_leave_the_pane() {
        for backward in [false, true] {
            let tabbed = PaneEvent::TabbedOut { backward };
            assert!(is_for_the_app(&tabbed, false));
            assert!(!is_for_the_app(&tabbed, true));
        }
        assert!(is_for_the_app(&PaneEvent::Focused, true));
    }

    #[test]
    fn a_box_shows_over_a_page_that_a_person_sees_and_no_agent_has() {
        let showing = Some(BrowserPaneVisibility::Showing);
        assert!(is_for_a_person(true, showing, false));
        assert!(is_for_a_person(true, None, false));
        assert!(!is_for_a_person(false, showing, false));
        assert!(!is_for_a_person(true, showing, true));
        for out_of_sight in [
            BrowserPaneVisibility::Hidden,
            BrowserPaneVisibility::Parked,
            BrowserPaneVisibility::Offscreen,
        ] {
            assert!(!is_for_a_person(true, Some(out_of_sight), false));
        }
    }

    #[test]
    fn a_pane_is_expected_until_the_last_list_is_gone() {
        let mut expected = Expected::default();
        let of = |window| (window, "persist:kng-p1-terminals".to_owned());
        expected.note(&of(None), true);
        expected.note(&of(None), true);
        expected.note(&of(Some(3)), true);
        expected.note(&of(None), false);
        assert!(expected.has(&of(None)));
        expected.note(&of(None), false);
        assert!(!expected.has(&of(None)));
        // One too many changes nothing.
        expected.note(&of(None), false);
        expected.note(&of(None), true);
        assert!(expected.has(&of(None)));
        expected.page_left(None);
        assert!(!expected.has(&of(None)) && expected.has(&of(Some(3))));
    }

    #[test]
    fn only_another_place_in_the_same_page_is_no_new_document() {
        let now = "https://example.com/a#top";
        assert!(is_in_page(now, "https://example.com/a#end"));
        assert!(is_in_page(
            "https://example.com/a",
            "https://example.com/a#end"
        ));
        assert!(!is_in_page(now, "https://example.com/a"), "it loads again");
        assert!(!is_in_page(now, "https://example.com/b#top"));
    }

    #[test]
    fn a_page_that_did_not_load_says_so_and_stops() {
        let failed = |error| {
            told(&PaneEvent::NavigationFinished {
                url: "http://localhost:1/".to_owned(),
                error: Some(error),
                still_loading: false,
            })
        };
        assert_eq!(
            failed(NavigationError::CannotConnect),
            [
                PaneTells::DidFailLoad {
                    code: Some(-102),
                    is_main_frame: Some(true)
                },
                PaneTells::DidStopLoading
            ]
        );
        assert_eq!(
            failed(NavigationError::Canceled),
            [PaneTells::DidStopLoading]
        );
    }
}
