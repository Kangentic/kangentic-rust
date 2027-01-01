//! Opens and closes the caller's one browser page: in a pane when the app can show one, else in a hidden window.
//!
//! Everything a call can be refused for is checked before a window hears of it. A window answers only by
//! registering its pane, so a refusal after that would be a wait that runs out.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_shared_domain::browser::{
    is_design_agent_browser_owner, parse_command_terminal_browser_owner,
    parse_design_agent_browser_owner,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{BROWSER_PANE_OPEN_TIMEOUT_MS, BrowserPaneOpenPurpose};
use serde::Serialize;

use crate::drive::navigation::{navigate_guest, validate_navigation_url};
use crate::drive::pane_driver::{
    DriveRefusal, DriveRequest, DriveTier, Driven, PaneDriver, capability_gate,
};
use crate::drive::passkeys::PasskeyGuard;
use crate::drive::targets::TargetSelector;
use crate::lanes::design_browser::{DesignBrowser, is_on_server, is_web_url};
use crate::lanes::{LaneManager, OpenLane};
use crate::pane::pane_reasons::{BrowserPaneReason, PaneReasons};
use crate::pane::pop_out::{PopOutOwner, PopOutWindows};
use crate::registry::guest_stores::GuestId;
use crate::registry::state_files::BrowserUrlStore;
use crate::registry::surface_reach::{NO_CALLER_BROWSER_DETAIL, caller_may_reach_surface};
use crate::registry::{
    AwaitedPane, BrowserPaneEntry, BrowserPaneStatus, BrowserSurfaceKind, PaneRegistry,
    PaneUnregisterReason, short,
};
use crate::sync::lock;
use kangentic_shared_domain::browser::ResolvedBrowserAutomationConfig;

/// How long a window has to take its panes down.
pub const PANE_CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

pub(crate) const PANE_OPEN_TIMEOUT: Duration = Duration::from_millis(BROWSER_PANE_OPEN_TIMEOUT_MS);

pub const DESIGN_PAGE_REOPENED_NOTE: &str = "This is a fresh load of the address your hidden page was last on. \
     Cookies and localStorage were kept. Anything else was not: redo the clicks, scrolls and viewport size that led \
     to the view you were drawing.";

pub const DESIGN_BUILD_STARTING_DETAIL: &str = "Kangentic is still starting this task's serve command, so there is \
     no page to capture yet. Call the tool again in a moment: it opens the page in your browser once the build serves \
     it.";

/// An opening that ended this way says nothing about its address.
const INTERRUPTED_OPEN_KINDS: [&str; 4] = [
    "lane-swept",
    "pane-destroyed",
    "surface-opening",
    "surface-exists",
];

const APP_WINDOW_GONE: &str = "The Kangentic window is not available.";

/// The project the user has open, as it was when a call came.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CurrentProject {
    pub id: Option<String>,
    pub path: Option<PathBuf>,
}

/// What a project's own settings say about the Browser.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrowserOverrides {
    pub enabled: Option<bool>,
    pub default_url: Option<String>,
}

/// The app that `kangentic.json`'s serve command starts for a Design agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServedBuild {
    Starting,
    Ready { url: String },
}

/// What the opener asks of the app. A lookup that fails answers no, and the app reports it.
pub trait OpenerHost: Send + Sync {
    fn current_project(&self) -> CurrentProject;
    /// Any project's folder, open or not.
    fn project_path(&self, project_id: &str) -> Option<PathBuf>;
    fn folder_exists(&self, folder: &Path) -> bool;
    fn browser_overrides(&self, project: &Path) -> Option<BrowserOverrides>;
    fn task_exists(&self, project_id: &str, task_id: &str) -> bool;
    /// Whether a terminal runs in this place of the Command Terminal panel.
    fn command_terminal_live(&self, project_id: &str, slot: &str) -> bool;
    fn served_build(&self, task_id: &str) -> Option<ServedBuild>;
    /// Whether the user has the task's window open.
    fn detail_is_open(&self, project_id: &str, task_id: &str) -> bool;
    /// Tells every window to mount this owner's pane (`BROWSER_PANE_OPEN_REQUEST`). False with no window.
    fn request_open(&self, project_id: &str, owner: &str, purpose: BrowserPaneOpenPurpose) -> bool;
    /// Tells every window to close these owners' panes (`BROWSER_PANE_CLOSE_REQUEST`). False with no window.
    fn request_close(&self, project_id: &str, owners: &[String]) -> bool;
}

/// Who calls, and what the settings let them do.
#[derive(Debug, Clone)]
pub struct PaneCaller {
    pub project_id: String,
    pub session_id: Option<String>,
    /// The owner key: a task, a Command Terminal or a Design agent.
    pub task_id: Option<String>,
    pub capability: DriveTier,
    pub config: ResolvedBrowserAutomationConfig,
}

impl PaneCaller {
    /// # Errors
    /// For a caller that owns no page.
    pub(crate) fn owner(&self) -> Result<&str, DriveRefusal> {
        given(self.task_id.as_deref())
            .ok_or_else(|| DriveRefusal::new("no-caller-task", NO_CALLER_BROWSER_DETAIL))
    }

    pub(crate) fn drive(&self, handle: &str) -> DriveRequest {
        DriveRequest {
            selector: TargetSelector {
                session_id: Some(handle.to_owned()),
                task_id: None,
                project_id: Some(self.project_id.clone()),
                caller_session_id: self.session_id.clone(),
                caller_task_id: self.task_id.clone(),
            },
            capability: self.capability,
            config: self.config,
            lock_wait: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct OpenPaneInput {
    pub caller: PaneCaller,
    /// An empty one counts as given, and leads nowhere.
    pub url: Option<String>,
    pub purpose: BrowserPaneOpenPurpose,
    pub reason: String,
    /// A capture for a design wants the served build, not wherever the last turn ended.
    pub for_capture: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenPaneData {
    pub opened: bool,
    pub navigated: bool,
    pub url: String,
    pub pane: BrowserPaneStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lane_id: Option<String>,
    /// Only there when true.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub offscreen: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<&'static str>,
    /// The note of the call that went to the page ([`Driven::note`]), which the tool says beside this.
    #[serde(skip)]
    pub driver_note: Option<&'static str>,
}

impl OpenPaneData {
    const fn shown(opened: bool, navigated: bool, url: String, pane: BrowserPaneStatus) -> Self {
        Self {
            opened,
            navigated,
            url,
            pane,
            lane_id: None,
            offscreen: false,
            note: None,
            driver_note: None,
        }
    }

    fn hidden(opened: bool, navigated: bool, url: String, pane: BrowserPaneStatus) -> Self {
        Self {
            lane_id: Some(pane.session_id.clone()),
            offscreen: true,
            ..Self::shown(opened, navigated, url, pane)
        }
    }
}

#[derive(Debug, Clone)]
pub struct ClosePaneInput {
    pub project_id: String,
    pub caller_session_id: Option<String>,
    pub caller_task_id: Option<String>,
    /// A page's handle.
    pub session_id: Option<String>,
    pub task_id: Option<String>,
    pub all: bool,
    pub include_other_projects: bool,
    pub config: ResolvedBrowserAutomationConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedPaneSummary {
    pub session_id: String,
    pub kind: BrowserSurfaceKind,
    pub task_id: String,
    pub project_id: Option<String>,
    pub url: Option<String>,
}

impl From<&BrowserPaneStatus> for ClosedPaneSummary {
    fn from(pane: &BrowserPaneStatus) -> Self {
        Self {
            session_id: pane.session_id.clone(),
            kind: pane.kind,
            task_id: pane.task_id.clone(),
            project_id: pane.project_id.clone(),
            url: pane.url.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkippedPaneSummary {
    #[serde(flatten)]
    pub pane: ClosedPaneSummary,
    pub reason: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedWindowSummary {
    pub task_id: String,
    pub project_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CloseScope {
    ThisProject,
    AllProjects,
    OwnSurface,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosePaneData {
    pub closed: Vec<ClosedPaneSummary>,
    pub closed_windows: Vec<ClosedWindowSummary>,
    pub skipped: Vec<SkippedPaneSummary>,
    pub scope: CloseScope,
    pub other_project_pane_count: usize,
}

/// An empty text counts as none.
fn given(value: Option<&str>) -> Option<&str> {
    value.filter(|value| !value.is_empty())
}

fn refuse<Output>(kind: &'static str, detail: impl Into<String>) -> Result<Output, DriveRefusal> {
    Err(DriveRefusal::new(kind, detail))
}

fn gone(when: &str) -> DriveRefusal {
    DriveRefusal::new("pane-destroyed", format!("{when} Retry."))
}

/// The parts a [`PaneOpener`] works with.
pub struct PaneOpenerParts {
    pub registry: Arc<PaneRegistry>,
    pub driver: Arc<PaneDriver>,
    pub lanes: Arc<LaneManager>,
    pub designs: Arc<DesignBrowser>,
    pub reasons: Arc<PaneReasons>,
    pub passkeys: Arc<PasskeyGuard>,
    pub pop_outs: Arc<dyn PopOutWindows>,
    pub urls: BrowserUrlStore,
}

pub struct PaneOpener {
    pub(crate) parts: PaneOpenerParts,
    /// `None` until the app has started.
    host: Mutex<Option<Arc<dyn OpenerHost>>>,
}

impl PaneOpener {
    #[must_use]
    pub fn new(parts: PaneOpenerParts) -> Self {
        Self {
            parts,
            host: Mutex::default(),
        }
    }

    pub fn set_host(&self, host: Option<Arc<dyn OpenerHost>>) {
        *lock(&self.host) = host;
    }

    fn host(&self) -> Option<Arc<dyn OpenerHost>> {
        lock(&self.host).clone()
    }

    fn live_surface(
        &self,
        owner: &str,
        project: &str,
        kind: BrowserSurfaceKind,
    ) -> Option<BrowserPaneEntry> {
        let registry = &self.parts.registry;
        registry
            .by_task(owner, Some(project))
            .into_iter()
            .find(|entry| entry.kind == kind && registry.resolve_live_guest(entry).is_ok())
    }

    pub(crate) fn live_pane(&self, owner: &str, project: &str) -> Option<BrowserPaneEntry> {
        self.live_surface(owner, project, BrowserSurfaceKind::Pane)
    }

    /// The address of an owner's hidden page. A pane that takes its place opens there.
    #[must_use]
    pub fn offscreen_surface_url(&self, owner: &str, project: &str) -> Option<String> {
        let entry = self.live_surface(owner, project, BrowserSurfaceKind::Lane)?;
        let now = self.parts.registry.status(&entry.session_id);
        now.and_then(|pane| pane.entry.url).or(entry.url)
    }

    async fn navigate(
        &self,
        caller: &PaneCaller,
        handle: &str,
        url: &str,
        what: &str,
    ) -> Result<(String, Driven<BrowserPaneStatus>), DriveRefusal> {
        let url = validate_navigation_url(url, &caller.config)?;
        let address = url.clone();
        let Driven { data: (), note } = self
            .parts
            .driver
            .with_guest(caller.drive(handle), move |guest, _| async move {
                navigate_guest(&guest, &address).await
            })
            .await?;
        let pane = self.parts.registry.status(handle);
        let data = pane.ok_or_else(|| gone(&format!("{what} closed while navigating.")))?;
        Ok((url, Driven { data, note }))
    }

    /// Drives a pane that just registered, which proves an agent can. `None` when it went meanwhile.
    pub(crate) async fn prove(
        &self,
        caller: &PaneCaller,
        handle: &str,
    ) -> Result<Driven<Option<BrowserPaneStatus>>, DriveRefusal> {
        let (registry, asked) = (Arc::clone(&self.parts.registry), handle.to_owned());
        self.parts
            .driver
            .with_guest(caller.drive(handle), move |_, _| async move {
                Ok(registry.status(&asked))
            })
            .await
    }

    async fn open_offscreen(
        &self,
        input: &OpenPaneInput,
        owner: &str,
        url: Option<&str>,
    ) -> Result<OpenPaneData, DriveRefusal> {
        let (caller, registry) = (&input.caller, &self.parts.registry);
        let project = caller.project_id.as_str();
        if let Some(existing) = self.live_surface(owner, project, BrowserSurfaceKind::Lane) {
            let handle = existing.session_id.as_str();
            if let Some(url) = given(url) {
                let navigated = self.navigate(caller, handle, url, "The browser surface");
                let (url, pane) = navigated.await?;
                return Ok(OpenPaneData {
                    driver_note: pane.note,
                    ..OpenPaneData::hidden(false, true, url, pane.data)
                });
            }
            let pane = registry.status(handle);
            let pane = pane.ok_or_else(|| gone("The browser surface closed while opening."))?;
            let Some(url) = given(pane.url.as_deref()).map(str::to_owned) else {
                return refuse(
                    "no-url",
                    "Your browser surface is on no page. Pass the `url` argument (for example http://localhost:5173).",
                );
            };
            registry.touch(handle);
            return Ok(OpenPaneData::hidden(false, false, url, pane));
        }
        if self.parts.lanes.has_lane_for(owner) {
            return refuse(
                "surface-opening",
                "Your browser surface is already open and still loading its first page. Retry in a moment. If that \
                 page never loads, the surface is abandoned and a retry opens a new one.",
            );
        }
        let is_designer = is_design_agent_browser_owner(owner);
        let saved = || {
            let project = self.host()?.project_path(project)?;
            self.parts.urls.get(&project, owner)
        };
        let url = match url {
            Some(url) => Some(url.to_owned()),
            None if is_designer => None,
            None => saved(),
        };
        let Some(url) = url.filter(|url| !url.is_empty()) else {
            return refuse(
                "no-url",
                if is_designer {
                    "Call kangentic_browser_open_pane with the `url` of the page to draw from. Kangentic found none to \
                     open by itself: no served build is ready, no page is kept from an earlier turn, and it could read \
                     no project default URL."
                } else {
                    "Pass an explicit `url`. You have no saved Browser URL, and your project is not the one currently \
                     open in Kangentic, so its default URL cannot be read. The browser itself will open fine."
                },
            );
        };
        let url = validate_navigation_url(&url, &caller.config)?;
        let opening = self.parts.lanes.open(OpenLane {
            task_id: owner.to_owned(),
            project_id: project.to_owned(),
            owner_session_id: caller.session_id.clone(),
            url: url.clone(),
        });
        let lane = opening.await?;
        let pane = registry.status(&lane.lane_id);
        let pane =
            pane.ok_or_else(|| gone("The browser surface closed immediately after opening."))?;
        Ok(OpenPaneData::hidden(true, true, url, pane))
    }

    /// A Design agent draws in a hidden page of its own, and never touches the task's.
    async fn open_design(
        &self,
        input: &OpenPaneInput,
        host: &dyn OpenerHost,
        owner: &str,
        task: &str,
    ) -> Result<OpenPaneData, DriveRefusal> {
        let project = input.caller.project_id.as_str();
        let current = host.current_project();
        let overrides = if current.id.as_deref() == Some(project) {
            current.path.and_then(|path| host.browser_overrides(&path))
        } else {
            None
        }
        .unwrap_or_default();
        if overrides.enabled == Some(false) {
            return refuse(
                "browser-pane-disabled",
                "The Browser is turned off for this project. Ask the user to enable it in Settings -> Browser, then \
                 retry.",
            );
        }
        if given(input.url.as_deref()).is_some()
            || self
                .live_surface(owner, project, BrowserSurfaceKind::Lane)
                .is_some()
            || self.parts.lanes.has_lane_for(owner)
        {
            return self
                .open_offscreen(input, owner, input.url.as_deref())
                .await;
        }
        let build = host.served_build(task);
        if input.for_capture && build == Some(ServedBuild::Starting) {
            return refuse("served-build-starting", DESIGN_BUILD_STARTING_DETAIL);
        }
        let served = match build {
            Some(ServedBuild::Ready { url }) => Some(url),
            _ => None,
        };
        let last_address = self.parts.designs.remembered_url(task);
        let captures_elsewhere = input.for_capture
            && served
                .as_deref()
                .is_some_and(|served| !is_on_server(last_address.as_deref(), served));
        let remembered = last_address.filter(|_| !captures_elsewhere);
        let is_remembered = remembered.is_some();
        let url = remembered.or(served).or(overrides.default_url);
        let opened = self.open_offscreen(input, owner, url.as_deref()).await;
        if !is_remembered {
            return opened;
        }
        match opened {
            Ok(data) => Ok(OpenPaneData {
                note: Some(DESIGN_PAGE_REOPENED_NOTE),
                ..data
            }),
            Err(refusal) => {
                if !INTERRUPTED_OPEN_KINDS.contains(&refusal.kind) {
                    self.parts.designs.forget(task);
                }
                Err(refusal)
            }
        }
    }

    /// Opens the caller's page, or goes to `url` in the one it has.
    ///
    /// # Errors
    /// With what the agent reads. The reason given before stays then.
    pub async fn open(&self, input: OpenPaneInput) -> Result<OpenPaneData, DriveRefusal> {
        let caller = &input.caller;
        let owner = caller.owner()?;
        capability_gate(caller.capability, &caller.config)?;
        let Some(host) = self.host() else {
            return refuse(
                "app-not-ready",
                "Kangentic is still starting up. Retry in a moment.",
            );
        };
        let reasons = &self.parts.reasons;
        let previous = reasons.get(owner);
        // The pane reads it as soon as it mounts, so it is there before the pane.
        if js::trim(&input.reason).is_empty() {
            reasons.clear(owner);
        } else {
            reasons.set(
                owner,
                BrowserPaneReason {
                    purpose: input.purpose,
                    reason: input.reason.clone(),
                    session_id: caller.session_id.clone(),
                },
            );
        }
        let opened = match parse_design_agent_browser_owner(owner) {
            Some(task) => self.open_design(&input, &*host, owner, task).await,
            None => self.open_own(&input, &*host, owner).await,
        };
        if opened.is_err() {
            match previous {
                Some(previous) => reasons.set(owner, previous),
                None => reasons.clear(owner),
            }
        }
        opened
    }

    async fn open_own(
        &self,
        input: &OpenPaneInput,
        host: &dyn OpenerHost,
        owner: &str,
    ) -> Result<OpenPaneData, DriveRefusal> {
        let (caller, registry) = (&input.caller, &self.parts.registry);
        let project = caller.project_id.as_str();
        let current = host.current_project();
        let asked = given(input.url.as_deref());
        // A pane that is there can still be out of sight.
        let show = || {
            if input.purpose == BrowserPaneOpenPurpose::ForUser {
                host.request_open(project, owner, input.purpose);
            }
        };
        if let Some(live) = self.live_pane(owner, project) {
            let handle = live.session_id.as_str();
            if let Some(url) = asked {
                let (url, pane) = self
                    .navigate(caller, handle, url, "The Browser pane")
                    .await?;
                show();
                return Ok(OpenPaneData {
                    driver_note: pane.note,
                    ..OpenPaneData::shown(false, true, url, pane.data)
                });
            }
            let pane = registry.status(handle);
            let pane = pane.ok_or_else(|| gone("The Browser pane closed while opening."))?;
            if let Some(url) = given(pane.url.as_deref()).map(str::to_owned) {
                registry.touch(handle);
                show();
                return Ok(OpenPaneData::shown(false, false, url, pane));
            }
        }
        let path = current
            .path
            .filter(|_| current.id.as_deref() == Some(project));
        let Some(path) = path else {
            return self
                .open_offscreen(input, owner, input.url.as_deref())
                .await;
        };
        let terminal = parse_command_terminal_browser_owner(owner);
        // With no window open for the task, a pane would only load the page again where nobody sees it.
        if terminal.is_none()
            && self
                .live_surface(owner, project, BrowserSurfaceKind::Lane)
                .is_some()
            && !host.detail_is_open(project, owner)
        {
            return self
                .open_offscreen(input, owner, input.url.as_deref())
                .await;
        }
        let overrides = host.browser_overrides(&path).unwrap_or_default();
        if overrides.enabled == Some(false) {
            return refuse(
                "browser-pane-disabled",
                "The Browser pane is turned off for this project. Ask the user to enable it in Settings -> Browser, \
                 then retry.",
            );
        }
        if let Some(terminal) = terminal {
            if !host.command_terminal_live(project, terminal.slot) {
                return refuse(
                    "command-terminal-not-running",
                    "Your Command Terminal is no longer running, so its Browser pane has nowhere to open.",
                );
            }
        } else if !host.task_exists(project, owner) {
            return refuse(
                "task-not-found",
                format!("Task {owner} is not on this project's board."),
            );
        }
        let url = input
            .url
            .clone()
            .or_else(|| self.offscreen_surface_url(owner, project))
            .or_else(|| self.parts.urls.get(&path, owner))
            .or(overrides.default_url);
        let Some(url) = url.filter(|url| !url.is_empty()) else {
            return refuse(
                "no-url",
                "No URL to load: there is no saved Browser URL here and the project has no default. Pass the `url` \
                 argument (for example http://localhost:5173).",
            );
        };
        let url = validate_navigation_url(&url, &caller.config)?;
        // The pane reads its address when it mounts, and its page is guarded before the first load.
        self.parts.urls.set(&path, owner, &url);
        self.parts
            .passkeys
            .mark_agent_control(Some(project), Some(owner));
        if input.url.is_some()
            && let Some(kept) = self.parts.lanes.kept_page_of(owner)
        {
            // The pane takes this page as it is, and loads nothing.
            drop(kept.page.load(&url));
        }
        // With no pane the next page here is the user's. A hidden page that still waits for its pane is the agent's.
        let forget_if_nothing_opened = || {
            if !self.parts.lanes.has_lane_for(owner) {
                self.forget_control(Some(project), owner);
            }
        };
        if !host.request_open(project, owner, input.purpose) {
            forget_if_nothing_opened();
            return refuse("app-not-ready", APP_WINDOW_GONE);
        }
        let awaited = AwaitedPane {
            task_id: owner.to_owned(),
            project_id: project.to_owned(),
            exclude: Vec::new(),
        };
        let Some(entry) = registry
            .wait_for_live_pane(&awaited, PANE_OPEN_TIMEOUT)
            .await
        else {
            let waited = format!("{}s", PANE_OPEN_TIMEOUT.as_secs());
            let cause = if registry.has_unregistered_guest(project, owner) {
                format!(
                    "A page was still loading when the {waited} wait ran out, so it may be slow or not answering."
                )
            } else {
                forget_if_nothing_opened();
                format!(
                    "No loading page was found after {waited}, so the Browser pane probably did not mount and the \
                     address is probably not the cause."
                )
            };
            return refuse(
                "pane-open-timeout",
                format!("{cause} Retry, or call kangentic_browser_list_panes to see what is open."),
            );
        };
        let proved = self.prove(caller, &entry.session_id).await?;
        let closed = || gone("The Browser pane closed immediately after opening.");
        Ok(OpenPaneData {
            driver_note: proved.note,
            ..OpenPaneData::shown(true, true, url, proved.data.ok_or_else(closed)?)
        })
    }

    /// The owner's page is closed, so the next one it opens is the user's.
    fn forget_control(&self, project: Option<&str>, owner: &str) {
        self.parts.passkeys.forget_agent_control(project, owner);
    }

    fn pop_out_of(project: &str, owner: &str) -> PopOutOwner {
        PopOutOwner {
            project_id: project.to_owned(),
            owner_key: owner.to_owned(),
        }
    }

    fn is_detached(&self, project: &str, owner: &str) -> bool {
        let owner = Self::pop_out_of(project, owner);
        self.parts.pop_outs.window_for(&owner).is_some()
    }

    fn close_detached(&self, project: &str, owner: &str) -> bool {
        let is_open = self.is_detached(project, owner);
        if is_open {
            self.parts.pop_outs.close(&Self::pop_out_of(project, owner));
        }
        is_open
    }

    /// A page that closed itself does not come back at its address: loading it again could send its form again.
    pub fn close_after_page_closed(&self, project: &str, owner: &str) {
        let Some(host) = self.host() else {
            return;
        };
        if let Some(path) = host.project_path(project) {
            self.parts.urls.clear(&path, owner);
        }
        host.request_close(project, &[owner.to_owned()]);
        self.close_detached(project, owner);
    }

    /// The page called `window.close()`.
    pub fn retire_page_that_closed_itself(&self, guest: GuestId) {
        let entry = self.parts.registry.by_guest(guest);
        tracing::info!(
            "[browser-pane] page closed itself wc={guest} task={}",
            entry.as_ref().map_or("none", |entry| short(&entry.task_id))
        );
        let Some(entry) = entry else {
            return;
        };
        self.parts.reasons.clear(&entry.task_id);
        self.forget_control(entry.project_id.as_deref(), &entry.task_id);
        self.parts
            .registry
            .unregister_guest(guest, PaneUnregisterReason::PageClosed);
        if let Some(project) = given(entry.project_id.as_deref()) {
            self.close_after_page_closed(project, &entry.task_id);
        }
    }

    /// Closes a page nobody used for half an hour, and keeps its address. False when it stays.
    pub fn close_idle(&self, entry: &BrowserPaneEntry) -> bool {
        const IDLE: PaneUnregisterReason = PaneUnregisterReason::IdleClosed;
        let owner = entry.task_id.as_str();
        if let Some(task) = parse_design_agent_browser_owner(owner) {
            return self.parts.designs.close(task, IDLE) > 0;
        }
        let (Some(host), Some(project)) = (self.host(), given(entry.project_id.as_deref())) else {
            return false;
        };
        if entry.kind == BrowserSurfaceKind::Lane {
            let url = self.offscreen_surface_url(owner, project);
            // A project folder that was moved or deleted does not come back for this.
            let folder = host
                .project_path(project)
                .filter(|folder| host.folder_exists(folder));
            if let (Some(url), Some(folder)) = (url.filter(|url| is_web_url(Some(url))), folder) {
                self.parts.urls.set(&folder, owner, &url);
            }
            if !self.parts.lanes.destroy(&entry.session_id, IDLE) {
                return false;
            }
        } else {
            if !host.request_close(project, &[owner.to_owned()]) {
                return false;
            }
            self.parts.registry.unregister(&entry.session_id, IDLE);
        }
        self.parts.reasons.clear(owner);
        self.forget_control(Some(project), owner);
        true
    }

    /// Which pages a close means.
    fn targets_of(
        &self,
        input: &ClosePaneInput,
        listed: Vec<BrowserPaneStatus>,
        has_own_window: bool,
    ) -> Result<Vec<BrowserPaneStatus>, DriveRefusal> {
        let registry = &self.parts.registry;
        let caller = input.caller_task_id.as_deref();
        if input.all {
            let mut pool = if input.include_other_projects && !is_designer(caller) {
                registry.list()
            } else {
                listed
            };
            pool.retain(|pane| caller_may_reach_surface(caller, &pane.task_id));
            return Ok(pool);
        }
        let reaches_all = input.include_other_projects && names_target(input);
        let resolved = registry.resolve_target(&TargetSelector {
            session_id: input.session_id.clone(),
            task_id: input.task_id.clone(),
            project_id: (!reaches_all).then(|| input.project_id.clone()),
            caller_session_id: input.caller_session_id.clone(),
            caller_task_id: input.caller_task_id.clone(),
        });
        match resolved {
            Ok(entry) => Ok(registry.status(&entry.session_id).into_iter().collect()),
            Err(_) if has_own_window => Ok(Vec::new()),
            Err(refusal) => Err(refusal.into()),
        }
    }

    /// Closes pages and the windows they are in, and says what is closed and what is not.
    ///
    /// # Errors
    /// With what the agent reads.
    pub async fn close(&self, input: ClosePaneInput) -> Result<ClosePaneData, DriveRefusal> {
        if !input.config.enabled {
            return refuse(
                "automation-disabled",
                "Browser automation is turned off. Enable it in Settings -> Browser automation.",
            );
        }
        let registry = &self.parts.registry;
        let project = input.project_id.as_str();
        let caller = input.caller_task_id.as_deref();
        let listed = registry.list_for_project(project, caller);
        let sweeps_all = input.all && input.include_other_projects && !is_designer(caller);
        let mut outcome = ClosePaneData {
            closed: Vec::new(),
            closed_windows: Vec::new(),
            skipped: Vec::new(),
            scope: if is_designer(caller) && input.all {
                CloseScope::OwnSurface
            } else if input.include_other_projects {
                CloseScope::AllProjects
            } else {
                CloseScope::ThisProject
            },
            other_project_pane_count: if sweeps_all {
                0
            } else {
                listed.other_project_pane_count
            },
        };
        let host = self.host();
        let has_window =
            |project: &str, owner: &str| host.is_some() && self.is_detached(project, owner);
        // A window can be there with no page registered in it.
        let own_window = given(caller)
            .filter(|owner| !input.all && !names_target(&input) && has_window(project, owner));
        let targets = self.targets_of(&input, listed.panes, own_window.is_some())?;

        let mut windows: Vec<ClosedWindowSummary> = Vec::new();
        let owners = targets
            .iter()
            .filter_map(|pane| Some((given(pane.project_id.as_deref())?, pane.task_id.as_str())))
            .chain(own_window.map(|owner| (project, owner)));
        for (project, owner) in owners {
            let window = ClosedWindowSummary {
                task_id: owner.to_owned(),
                project_id: project.to_owned(),
            };
            if !windows.contains(&window) && has_window(project, owner) {
                windows.push(window);
            }
        }
        let (lanes, panes): (Vec<_>, Vec<_>) = targets
            .iter()
            .partition(|pane| pane.kind == BrowserSurfaceKind::Lane);
        for lane in lanes {
            const CLOSED: PaneUnregisterReason = PaneUnregisterReason::LaneDestroyed;
            let is_closed = match parse_design_agent_browser_owner(&lane.task_id) {
                Some(task) => self.parts.designs.close(task, CLOSED) > 0,
                None => self.parts.lanes.destroy(&lane.session_id, CLOSED),
            };
            if is_closed {
                outcome.closed.push(lane.into());
            }
        }
        let closing = targets
            .iter()
            .map(|pane| (pane.project_id.as_deref(), pane.task_id.as_str()));
        let of_windows = windows
            .iter()
            .map(|window| (Some(window.project_id.as_str()), window.task_id.as_str()));
        for (project, owner) in closing.chain(of_windows) {
            self.parts.reasons.clear(owner);
            self.forget_control(project, owner);
        }
        let window_owners = windows.iter().map(|window| window.task_id.as_str());
        if panes.is_empty() && windows.is_empty() {
            return Ok(outcome);
        }
        let Some(host) = host.as_ref() else {
            return refuse("app-not-ready", APP_WINDOW_GONE);
        };
        let handles: Vec<String> = panes.iter().map(|pane| pane.session_id.clone()).collect();
        registry.mark_deliberate_close(&handles);
        let mut owners: Vec<String> = Vec::new();
        for owner in panes
            .iter()
            .map(|pane| pane.task_id.as_str())
            .chain(window_owners)
        {
            if !owners.iter().any(|known| known == owner) {
                owners.push(owner.to_owned());
            }
        }
        // As in the original, this names the caller's project for the panes of other projects too. It comes
        // before the windows close, or a closing window would put its pane back into the task's.
        if !host.request_close(project, &owners) {
            return refuse("app-not-ready", APP_WINDOW_GONE);
        }
        outcome.closed_windows = windows
            .into_iter()
            .filter(|window| self.close_detached(&window.project_id, &window.task_id))
            .collect();
        let still_open = registry
            .wait_for_panes_gone(&handles, PANE_CLOSE_TIMEOUT)
            .await;
        for pane in panes {
            if still_open.contains(&pane.session_id) {
                outcome.skipped.push(SkippedPaneSummary {
                    pane: pane.into(),
                    reason: "Still registered after the close request, so it was not closed.",
                });
            } else {
                outcome.closed.push(pane.into());
            }
        }
        Ok(outcome)
    }
}

fn is_designer(caller: Option<&str>) -> bool {
    caller.is_some_and(is_design_agent_browser_owner)
}

fn names_target(input: &ClosePaneInput) -> bool {
    given(input.session_id.as_deref()).is_some() || given(input.task_id.as_deref()).is_some()
}
