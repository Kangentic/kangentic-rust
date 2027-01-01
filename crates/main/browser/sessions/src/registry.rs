//! The open browser pages: who each belongs to, and under which handle an agent drives it.
//!
//! A handle names one page for that page's whole life. The same page registered again keeps its handle, and a
//! different page always gets a new one, so an agent never addresses another tab without knowing.

pub mod guest_stores;
pub mod guests;
pub mod state_files;
pub mod surface_reach;

use std::collections::HashSet;
use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_shared_domain::browser::{
    BrowserOwnerKind, browser_owner_kind, browser_partition_for_owner,
    parse_command_terminal_browser_owner,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::BrowserPaneVisibility;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use uuid::Uuid;

use crate::drive::targets::{Surfaces, TargetRefusal, TargetSelector, surface_owner_phrase};
use crate::host::outside::Reports;
use crate::lanes::lay_bare;
use crate::registry::guest_stores::{
    GuestId, ThrottleOwners, ViewportMechanism, ViewportOverrides, ViewportSize,
};
use crate::registry::guests::{Guest, GuestKind, Guests};
use crate::registry::surface_reach::surface_is_listed_for;
use crate::sync::{guarded, lock};

/// How many pages that went are remembered, so their handles still get a true answer.
const RETIRED_SURFACE_MEMORY: usize = 64;

/// How long a page has to take off what an agent had set. One that hangs moves all the same.
const LAY_BARE_TIMEOUT: Duration = Duration::from_secs(1);

/// A pane comes before a hidden window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrowserSurfaceKind {
    Pane,
    /// A page in a hidden window.
    Lane,
}

impl BrowserSurfaceKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pane => "pane",
            Self::Lane => "lane",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserPaneEntry {
    /// The page's handle: `pane_` or `lane_` and 8 hex digits. Not an agent's session id, which is
    /// `owner_session_id`.
    pub session_id: String,
    /// The agent session it serves. It changes in place when a conversation starts over.
    pub owner_session_id: Option<String>,
    /// The owner key: a task, a Command Terminal or a Design agent.
    pub task_id: String,
    pub project_id: Option<String>,
    #[serde(rename = "webContentsId")]
    pub guest: GuestId,
    /// The last address the app heard of.
    pub url: Option<String>,
    pub registered_at: i64,
    /// When it was last registered, driven, or put on or off the user's screen. The idle sweep goes by it.
    pub last_used_at: i64,
    pub kind: BrowserSurfaceKind,
    /// The size of the pane itself, as its window measures it. `None` for a hidden window, and before the
    /// first report.
    pub widget_size: Option<ViewportSize>,
    /// Whether the user can see it. An agent can drive it either way.
    pub visibility: BrowserPaneVisibility,
    /// Grows whenever its page comes to another window, or out of sight, and goes on living there. The original loads a
    /// new page each time.
    #[serde(skip)]
    pub moves: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterSurface {
    pub owner_session_id: Option<String>,
    pub task_id: String,
    pub project_id: Option<String>,
    #[serde(rename = "webContentsId")]
    pub guest: GuestId,
    pub url: Option<String>,
    /// A hidden window brings its handle. A pane gets one.
    #[serde(default)]
    pub handle: Option<String>,
    /// A pane when missing.
    #[serde(default)]
    pub kind: Option<BrowserSurfaceKind>,
    #[serde(default)]
    pub visibility: Option<BrowserPaneVisibility>,
}

/// An entry with what its page says now.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserPaneStatus {
    /// Its `url` is the page's own when the page still answers.
    #[serde(flatten)]
    pub entry: BrowserPaneEntry,
    pub alive: bool,
    pub debugger_attached: bool,
    pub owner: BrowserOwnerKind,
    pub command_terminal_slot: Option<String>,
}

impl Deref for BrowserPaneStatus {
    type Target = BrowserPaneEntry;

    fn deref(&self) -> &BrowserPaneEntry {
        &self.entry
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PaneUnregisterReason {
    RendererUnmount,
    GuestDestroyed,
    PageClosed,
    SelfHealDeadGuest,
    UserClosed,
    LaneDestroyed,
    IdleClosed,
}

impl PaneUnregisterReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RendererUnmount => "renderer-unmount",
            Self::GuestDestroyed => "guest-destroyed",
            Self::PageClosed => "page-closed",
            Self::SelfHealDeadGuest => "self-heal-dead-guest",
            Self::UserClosed => "user-closed",
            Self::LaneDestroyed => "lane-destroyed",
            Self::IdleClosed => "idle-closed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetiredSurface {
    pub handle: String,
    pub task_id: String,
    pub project_id: Option<String>,
    /// A page can go on under another handle.
    pub guest: GuestId,
    pub kind: BrowserSurfaceKind,
    pub reason: PaneUnregisterReason,
    pub retired_at: i64,
}

/// A project's own pages, and how many others it was not shown.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPanes {
    pub panes: Vec<BrowserPaneStatus>,
    pub other_project_pane_count: usize,
    pub unknown_project_pane_count: usize,
}

/// Which pane [`PaneRegistry::wait_for_live_pane`] waits for.
#[derive(Debug, Clone, Default)]
pub struct AwaitedPane {
    pub task_id: String,
    pub project_id: String,
    /// The pages it must not be, such as the one that is about to go. Each with its [`BrowserPaneEntry::moves`]: one
    /// that has moved since is as good as a new one.
    pub exclude: Vec<(GuestId, u32)>,
}

pub type PaneRegisteredHandler = Arc<dyn Fn(&BrowserPaneEntry) + Send + Sync>;
/// The last value says whether somebody asked for this close.
pub type PaneClosedHandler =
    Arc<dyn Fn(&BrowserPaneEntry, PaneUnregisterReason, bool) + Send + Sync>;
type MembershipListener = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct State {
    /// In the order they were registered.
    panes: Vec<BrowserPaneEntry>,
    retired: Vec<RetiredSurface>,
    deliberate_closes: HashSet<String>,
    /// On their way to another window, whose page has not registered them yet.
    moving: HashSet<GuestId>,
    /// How many pages came to another place so far. One count for all, so that a page never has an old number again.
    moves: u32,
}

impl State {
    fn retire(&mut self, entry: &BrowserPaneEntry, reason: PaneUnregisterReason, retired_at: i64) {
        self.retired.push(RetiredSurface {
            handle: entry.session_id.clone(),
            task_id: entry.task_id.clone(),
            project_id: entry.project_id.clone(),
            guest: entry.guest,
            kind: entry.kind,
            reason,
            retired_at,
        });
        let too_many = self.retired.len().saturating_sub(RETIRED_SURFACE_MEMORY);
        self.retired.drain(..too_many);
    }

    /// Takes out the lane of a page that a pane has again.
    fn take_lane_of(&mut self, guest: GuestId, now: i64) -> Option<BrowserPaneEntry> {
        let is_it = |entry: &BrowserPaneEntry| {
            entry.guest == guest && entry.kind == BrowserSurfaceKind::Lane
        };
        let place = self.panes.iter().position(is_it)?;
        let lane = self.panes.remove(place);
        self.retire(&lane, PaneUnregisterReason::LaneDestroyed, now);
        Some(lane)
    }
}

#[derive(Default)]
struct Listeners {
    membership: Vec<(u64, MembershipListener)>,
    membership_made: u64,
    registered: Option<PaneRegisteredHandler>,
    closed: Option<PaneClosedHandler>,
}

/// Ends the listening when it drops.
#[must_use = "dropping it stops the listening at once"]
pub struct MembershipSubscription {
    listeners: Arc<Mutex<Listeners>>,
    number: u64,
}

impl Drop for MembershipSubscription {
    fn drop(&mut self) {
        lock(&self.listeners)
            .membership
            .retain(|(number, _)| *number != self.number);
    }
}

/// Every handler runs after the change, with nothing locked, so it may call the registry again.
pub struct PaneRegistry {
    state: Mutex<State>,
    listeners: Arc<Mutex<Listeners>>,
    /// Wakes whoever waits for a page to come or go.
    changed: watch::Sender<()>,
    guests: Arc<Guests>,
    viewports: Arc<ViewportOverrides>,
    throttles: Arc<ThrottleOwners>,
    reports: Arc<dyn Reports>,
}

fn short_id(value: Option<&str>) -> &str {
    value
        .filter(|value| !value.is_empty())
        .map_or("none", short)
}

pub(crate) fn short(value: &str) -> &str {
    js::first_units(value, 8)
}

/// A new handle.
pub(crate) fn mint_handle(prefix: &str) -> String {
    let id = Uuid::new_v4().simple().to_string();
    format!("{prefix}{}", &id[..8])
}

impl PaneRegistry {
    #[must_use]
    pub fn new(
        guests: Arc<Guests>,
        viewports: Arc<ViewportOverrides>,
        throttles: Arc<ThrottleOwners>,
        reports: Arc<dyn Reports>,
    ) -> Self {
        Self {
            state: Mutex::default(),
            listeners: Arc::default(),
            changed: watch::Sender::new(()),
            guests,
            viewports,
            throttles,
            reports,
        }
    }

    fn notify_membership_changed(&self) {
        self.changed.send_replace(());
        let listeners = lock(&self.listeners).membership.clone();
        for (_, listener) in listeners {
            guarded("[browser-pane] membership handler", || listener());
        }
    }

    /// Calls `listener` after each page that comes or goes, a page that registers again included.
    pub fn on_membership_change(
        &self,
        listener: impl Fn() + Send + Sync + 'static,
    ) -> MembershipSubscription {
        let mut listeners = lock(&self.listeners);
        listeners.membership_made += 1;
        let number = listeners.membership_made;
        listeners.membership.push((number, Arc::new(listener)));
        MembershipSubscription {
            listeners: Arc::clone(&self.listeners),
            number,
        }
    }

    pub fn set_pane_closed_handler(&self, handler: Option<PaneClosedHandler>) {
        lock(&self.listeners).closed = handler;
    }

    pub fn set_pane_registered_handler(&self, handler: Option<PaneRegisteredHandler>) {
        lock(&self.listeners).registered = handler;
    }

    pub fn register(&self, input: RegisterSurface) -> BrowserPaneEntry {
        self.enter(input, false)
    }

    /// One that `is_on_its_way` to a window counts as there only when that window's page registers it.
    fn enter(&self, input: RegisterSurface, is_on_its_way: bool) -> BrowserPaneEntry {
        let now = self.guests.now();
        let kind = input.kind.unwrap_or(BrowserSurfaceKind::Pane);
        let mut state = lock(&self.state);
        let has_moved = state.moving.remove(&input.guest);
        if is_on_its_way {
            state.moving.insert(input.guest);
        }
        // Its handle says that nobody sees it, so the pane gets one of its own.
        let was_lane = (kind == BrowserSurfaceKind::Pane)
            .then(|| state.take_lane_of(input.guest, now))
            .flatten();
        if has_moved || was_lane.is_some() || kind == BrowserSurfaceKind::Lane {
            state.moves += 1;
        }
        let moves = state.moves;
        let existing = state
            .panes
            .iter_mut()
            .find(|entry| entry.guest == input.guest);
        if let Some(existing) = existing {
            if has_moved {
                existing.moves = moves;
            }
            existing.owner_session_id = input.owner_session_id;
            existing.task_id = input.task_id;
            existing.project_id = input.project_id;
            existing.url = input.url.or_else(|| existing.url.take());
            existing.visibility = input.visibility.unwrap_or(existing.visibility);
            existing.last_used_at = now;
            let entry = existing.clone();
            drop(state);
            tracing::info!(
                "[browser-pane] rebound handle={} owner={} task={} wc={}",
                entry.session_id,
                short_id(entry.owner_session_id.as_deref()),
                short(&entry.task_id),
                entry.guest
            );
            self.announce_registered(&entry);
            return entry;
        }
        let entry = BrowserPaneEntry {
            session_id: input.handle.unwrap_or_else(|| mint_handle("pane_")),
            owner_session_id: input.owner_session_id,
            task_id: input.task_id,
            project_id: input.project_id,
            guest: input.guest,
            url: input.url,
            registered_at: now,
            last_used_at: now,
            kind,
            widget_size: None,
            visibility: input.visibility.unwrap_or(match kind {
                BrowserSurfaceKind::Lane => BrowserPaneVisibility::Offscreen,
                BrowserSurfaceKind::Pane => BrowserPaneVisibility::Showing,
            }),
            moves,
        };
        // A handle that is brought twice names the newer page, as in the original's map.
        match state
            .panes
            .iter_mut()
            .find(|other| other.session_id == entry.session_id)
        {
            Some(other) => *other = entry.clone(),
            None => state.panes.push(entry.clone()),
        }
        drop(state);
        if was_lane.is_some() {
            // The size was the hidden window's, and that is gone.
            self.viewports.forget(input.guest);
        }
        tracing::info!(
            "[browser-pane] bound handle={} owner={} task={} wc={} kind={}",
            entry.session_id,
            short_id(entry.owner_session_id.as_deref()),
            short(&entry.task_id),
            entry.guest,
            kind.as_str()
        );
        if kind == BrowserSurfaceKind::Pane {
            self.reports.browser_pane_used();
        }
        self.announce_registered(&entry);
        entry
    }

    fn announce_registered(&self, entry: &BrowserPaneEntry) {
        let handler = lock(&self.listeners).registered.clone();
        if let Some(handler) = handler {
            guarded("[browser-pane] pane-registered handler", || handler(entry));
        }
        self.notify_membership_changed();
    }

    fn forget(&self, handle: &str, reason: PaneUnregisterReason) {
        let retired_at = self.guests.now();
        let (entry, is_deliberate) = {
            let mut state = lock(&self.state);
            let Some(place) = state
                .panes
                .iter()
                .position(|entry| entry.session_id == handle)
            else {
                return;
            };
            let entry = state.panes.remove(place);
            let is_deliberate = state.deliberate_closes.remove(handle);
            state.moving.remove(&entry.guest);
            state.retire(&entry, reason, retired_at);
            (entry, is_deliberate)
        };
        self.viewports.forget(entry.guest);
        self.throttles.forget(entry.guest);
        tracing::info!(
            "[browser-pane] unregister handle={handle} owner={} task={} wc={} project={} kind={} reason={}{}",
            short_id(entry.owner_session_id.as_deref()),
            short(&entry.task_id),
            entry.guest,
            entry.project_id.as_deref().unwrap_or("none"),
            entry.kind.as_str(),
            reason.as_str(),
            if is_deliberate { " deliberate" } else { "" }
        );
        self.notify_membership_changed();
        let handler = lock(&self.listeners).closed.clone();
        if let Some(handler) = handler {
            guarded("[browser-pane] pane-closed handler", || {
                handler(&entry, reason, is_deliberate)
            });
        }
    }

    /// Their next close is one somebody asked for, so nothing takes their place.
    pub fn mark_deliberate_close<Handle: AsRef<str>>(&self, handles: &[Handle]) {
        let mut state = lock(&self.state);
        for handle in handles {
            state.deliberate_closes.insert(handle.as_ref().to_owned());
        }
    }

    /// Whether somebody asked for the page to close, and it is still there.
    #[must_use]
    pub fn is_closing(&self, guest: GuestId) -> bool {
        let state = lock(&self.state);
        let mut its = state.panes.iter().filter(|entry| entry.guest == guest);
        its.any(|entry| state.deliberate_closes.contains(&entry.session_id))
    }

    /// The page goes on in another window, whose page registers it next. As with the new page of the original, nothing
    /// stays there that an agent had set for the old window: no size, no zoom that fitted it, no throttle.
    ///
    /// A lane is a pane again from here on. So what ends it now ends it as any other pane.
    pub async fn move_page(&self, guest: &Guest) {
        if let Some(lane) = self
            .by_guest(guest.id)
            .filter(|entry| entry.kind == BrowserSurfaceKind::Lane)
        {
            let pane = RegisterSurface {
                owner_session_id: lane.owner_session_id,
                task_id: lane.task_id,
                project_id: lane.project_id,
                guest: guest.id,
                url: lane.url,
                handle: None,
                kind: None,
                visibility: Some(BrowserPaneVisibility::Hidden),
            };
            self.enter(pane, true);
        }
        let sized = self.viewports.get(guest.id);
        if tokio::time::timeout(LAY_BARE_TIMEOUT, lay_bare(guest))
            .await
            .is_err()
        {
            tracing::warn!(
                "[browser-pane] a page did not answer when it went to another window wc={}",
                guest.id
            );
        }
        if let Some(sized) = &sized
            && sized.mechanism == ViewportMechanism::DeviceEmulation
        {
            guest.page.set_zoom_factor(sized.zoom_before);
        }
        if self.viewports.forget(guest.id) {
            self.viewports.push(guest.id, None);
        }
        self.throttles.forget(guest.id);
        lock(&self.state).moving.insert(guest.id);
    }

    pub fn unregister(&self, handle: &str, reason: PaneUnregisterReason) {
        self.forget(handle, reason);
    }

    /// For a pane that unmounts late: it takes its own page out, never the one that replaced it.
    pub fn unregister_guest(&self, guest: GuestId, reason: PaneUnregisterReason) {
        if let Some(entry) = self.by_guest(guest) {
            self.forget(&entry.session_id, reason);
        }
    }

    #[must_use]
    pub fn owner_key_of(&self, guest: GuestId) -> Option<String> {
        self.by_guest(guest).map(|entry| entry.task_id)
    }

    #[must_use]
    pub fn by_guest(&self, guest: GuestId) -> Option<BrowserPaneEntry> {
        lock(&self.state)
            .panes
            .iter()
            .find(|entry| entry.guest == guest)
            .cloned()
    }

    #[must_use]
    pub fn get(&self, handle: &str) -> Option<BrowserPaneEntry> {
        lock(&self.state)
            .panes
            .iter()
            .find(|entry| entry.session_id == handle)
            .cloned()
    }

    /// The entry as it is now, or as it was last when the page has gone.
    pub(crate) fn latest(&self, entry: &BrowserPaneEntry) -> BrowserPaneEntry {
        self.get(&entry.session_id).unwrap_or_else(|| entry.clone())
    }

    /// Whether anything changed.
    pub fn set_visibility(&self, guest: GuestId, visibility: BrowserPaneVisibility) -> bool {
        let now = self.guests.now();
        let mut state = lock(&self.state);
        let entry = state
            .panes
            .iter_mut()
            .find(|entry| entry.guest == guest && entry.visibility != visibility);
        let Some(entry) = entry else {
            return false;
        };
        if [entry.visibility, visibility].contains(&BrowserPaneVisibility::Showing) {
            entry.last_used_at = now;
        }
        entry.visibility = visibility;
        true
    }

    /// The owner moved on, so its next call no longer hears that its page closed for being idle.
    pub fn forget_idle_close(&self, owner: &str) {
        lock(&self.state).retired.retain(|surface| {
            surface.task_id != owner || surface.reason != PaneUnregisterReason::IdleClosed
        });
    }

    /// The page was used just now.
    pub fn touch(&self, handle: &str) {
        let now = self.guests.now();
        if let Some(entry) = lock(&self.state)
            .panes
            .iter_mut()
            .find(|entry| entry.session_id == handle)
        {
            entry.last_used_at = now;
        }
    }

    /// Whether anything changed. A pane with no size is one that is hidden, and says nothing.
    pub fn set_widget_size(&self, guest: GuestId, width: f64, height: f64) -> bool {
        let next = ViewportSize {
            width: js::round(width),
            height: js::round(height),
        };
        if next.width <= 0.0 || next.height <= 0.0 {
            return false;
        }
        let mut state = lock(&self.state);
        let entry = state
            .panes
            .iter_mut()
            .find(|entry| entry.guest == guest && entry.widget_size != Some(next));
        if let Some(entry) = entry {
            entry.widget_size = Some(next);
            return true;
        }
        false
    }

    pub fn update_url(&self, guest: GuestId, url: &str) {
        if let Some(entry) = lock(&self.state)
            .panes
            .iter_mut()
            .find(|entry| entry.guest == guest)
        {
            entry.url = Some(url.to_owned());
        }
    }

    /// Every owner with a page.
    #[must_use]
    pub fn task_ids(&self) -> HashSet<String> {
        let state = lock(&self.state);
        let owners = state.panes.iter().map(|entry| entry.task_id.clone());
        owners.filter(|owner| !owner.is_empty()).collect()
    }

    /// An owner's pages, in one project or in all.
    #[must_use]
    pub fn by_task(&self, task: &str, project: Option<&str>) -> Vec<BrowserPaneEntry> {
        let state = lock(&self.state);
        let matches = state.panes.iter().filter(|entry| {
            entry.task_id == task && (project.is_none() || entry.project_id.as_deref() == project)
        });
        matches.cloned().collect()
    }

    /// The page's own address, which also knows of moves inside one document.
    fn live_url(&self, entry: &BrowserPaneEntry) -> Option<String> {
        let live = self
            .guests
            .live(entry.guest)
            .and_then(|guest| guest.page.url().ok());
        live.filter(|url| !url.is_empty())
            .or_else(|| entry.url.clone())
    }

    fn status_of(&self, entry: BrowserPaneEntry) -> BrowserPaneStatus {
        let guest = self.guests.live(entry.guest);
        BrowserPaneStatus {
            alive: guest.is_some(),
            debugger_attached: guest.is_some_and(|guest| guest.driver.is_attached()),
            owner: browser_owner_kind(&entry.task_id),
            command_terminal_slot: parse_command_terminal_browser_owner(&entry.task_id)
                .map(|owner| owner.slot.to_owned()),
            entry: BrowserPaneEntry {
                url: self.live_url(&entry),
                ..entry
            },
        }
    }

    #[must_use]
    pub fn list(&self) -> Vec<BrowserPaneStatus> {
        let entries = lock(&self.state).panes.clone();
        entries
            .into_iter()
            .map(|entry| self.status_of(entry))
            .collect()
    }

    #[must_use]
    pub fn status(&self, handle: &str) -> Option<BrowserPaneStatus> {
        self.get(handle).map(|entry| self.status_of(entry))
    }

    /// A project's pages, for one caller. Another owner's Design agent page is neither shown nor counted.
    #[must_use]
    pub fn list_for_project(&self, project: &str, caller: Option<&str>) -> ProjectPanes {
        let mut found = ProjectPanes {
            panes: Vec::new(),
            other_project_pane_count: 0,
            unknown_project_pane_count: 0,
        };
        for status in self.list() {
            if !surface_is_listed_for(caller, &status.task_id) {
                continue;
            }
            match status.project_id.as_deref() {
                Some(own) if own == project => found.panes.push(status),
                Some(_) => found.other_project_pane_count += 1,
                None => found.unknown_project_pane_count += 1,
            }
        }
        found
    }

    /// The page a call means.
    ///
    /// # Errors
    /// When it means none, more than one, or one the caller may not reach.
    pub fn resolve_target(
        &self,
        selector: &TargetSelector,
    ) -> Result<BrowserPaneEntry, TargetRefusal> {
        let (open, retired) = {
            let state = lock(&self.state);
            (state.panes.clone(), state.retired.clone())
        };
        let surfaces = Surfaces {
            open: &open,
            retired: &retired,
            now: self.guests.now(),
            live_url: &|entry| self.live_url(entry),
        };
        surfaces.resolve(selector).cloned()
    }

    /// The page behind an entry. An entry whose page is gone goes too.
    ///
    /// # Errors
    /// When the page is gone.
    pub fn resolve_live_guest(
        &self,
        entry: &BrowserPaneEntry,
    ) -> Result<Arc<Guest>, TargetRefusal> {
        self.guests.live(entry.guest).ok_or_else(|| {
            self.forget(&entry.session_id, PaneUnregisterReason::SelfHealDeadGuest);
            TargetRefusal::new(
                "pane-destroyed",
                format!(
                    "Browser surface {} ({}) was destroyed. Call kangentic_browser_list_panes to see what is open, or \
                     kangentic_browser_open_pane to open your own browser again.",
                    entry.session_id,
                    surface_owner_phrase(&entry.task_id)
                ),
            )
        })
    }

    async fn wait_until(&self, timeout: Duration, is_so: impl Fn() -> bool) {
        let mut changed = self.changed.subscribe();
        // The registry is there as long as this call, so the wait never ends with an error.
        let _ = tokio::time::timeout(timeout, changed.wait_for(|()| is_so())).await;
    }

    /// Waits for an owner's pane to register with a page that is there. A hidden page is not enough.
    pub async fn wait_for_live_pane(
        &self,
        target: &AwaitedPane,
        timeout: Duration,
    ) -> Option<BrowserPaneEntry> {
        let find = || {
            let candidates = self.by_task(&target.task_id, Some(&target.project_id));
            candidates.into_iter().find(|entry| {
                entry.kind == BrowserSurfaceKind::Pane
                    && !target
                        .exclude
                        .iter()
                        .any(|(guest, moves)| *guest == entry.guest && *moves >= entry.moves)
                    && self.guests.live(entry.guest).is_some()
                    && !lock(&self.state).moving.contains(&entry.guest)
            })
        };
        self.wait_until(timeout, || find().is_some()).await;
        find()
    }

    /// Waits for pages to go, and names the ones still there when the time is over.
    pub async fn wait_for_panes_gone(&self, handles: &[String], timeout: Duration) -> Vec<String> {
        let still_there = || -> Vec<String> {
            let state = lock(&self.state);
            let is_open =
                |handle: &&String| state.panes.iter().any(|entry| entry.session_id == **handle);
            handles.iter().filter(is_open).cloned().collect()
        };
        self.wait_until(timeout, || still_there().is_empty()).await;
        still_there()
    }

    /// Whether an owner's pane has a page that did not register yet, because it is still loading.
    ///
    /// Likely, not certain. The Command Terminals of a project share a jar, so it can be another one's page.
    #[must_use]
    pub fn has_unregistered_guest(&self, project: &str, owner: &str) -> bool {
        let jar = browser_partition_for_owner(Some(project), Some(owner));
        self.guests.all_live().iter().any(|guest| {
            guest.kind == GuestKind::Pane && guest.jar == jar && self.by_guest(guest.id).is_none()
        })
    }

    /// The app is closing: lets go of every page.
    pub fn detach_all(&self) {
        let panes = {
            let mut state = lock(&self.state);
            state.deliberate_closes.clear();
            state.moving.clear();
            std::mem::take(&mut state.panes)
        };
        for entry in panes {
            if let Some(guest) = self.guests.live(entry.guest) {
                guest.driver.detach();
            }
        }
        self.notify_membership_changed();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        lock(&self.state).panes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
