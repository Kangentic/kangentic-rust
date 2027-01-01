//! What the messages of the browser ask of the rest of the app.

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_browser_pane::{PaneSystem, ProfileName};
use kangentic_browser_sessions::cookies::jar_seeder::JarSeeder;
use kangentic_browser_sessions::cookies::jar_sweep::{SavedJars, project_partitions};
use kangentic_browser_sessions::drive::agent_input::AgentInputSignal;
use kangentic_browser_sessions::drive::passkeys::PasskeyGuard;
use kangentic_browser_sessions::drive::viewport::Viewports;
use kangentic_browser_sessions::lanes::LaneManager;
use kangentic_browser_sessions::lanes::design_browser::DesignBrowser;
use kangentic_browser_sessions::pane::annotation_drafts::AnnotationDrafts;
use kangentic_browser_sessions::pane::pane_opener::{BrowserOverrides, PaneOpener, ServedBuild};
use kangentic_browser_sessions::pane::pane_reasons::PaneReasons;
use kangentic_browser_sessions::pane::pop_out::{PopOutWindows, relay_link_to_pop_out};
use kangentic_browser_sessions::registry::guest_stores::{
    GuestCrashes, GuestId, ViewportOverride, ViewportOverrides,
};
use kangentic_browser_sessions::registry::guests::{GuestOwner, Guests};
use kangentic_browser_sessions::registry::state_files::{
    BrowserUrlStore, CommandTerminalBrowserStore,
};
use kangentic_browser_sessions::registry::{
    BrowserSurfaceKind, PaneRegistry, PaneUnregisterReason, RegisterSurface,
};
use kangentic_config::config::{ConfigManager, Values};
use kangentic_design_serve::{DesignServes, ServeState};
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::SenderPage;
use kangentic_shared_types::{
    BrowserOffscreenSurface, BrowserPaneVisibility, CommandTerminalBrowserState,
};
use serde_json::Value;

use crate::app::{Failure, Sessions};

/// `sessionManager`, for the browser.
pub trait PaneSessions: Sessions {
    /// `agentStartPending`: the agent does not take what is typed yet.
    fn is_agent_starting(&self, session_id: &str) -> bool;

    /// `getSessionCommandCwd`: the folder that the agent works in.
    fn command_folder(&self, session_id: &str) -> Option<String>;

    /// `getSessionProjectId`
    fn project_of(&self, session_id: &str) -> Option<String>;

    /// `hasLiveSessionForTask`: one that runs or waits to, and is not being ended.
    fn has_live_session_for_task(&self, task_id: &str) -> bool;
}

/// `configManager.loadProjectOverrides(projectPath)?.browser`
pub trait BrowserSettings {
    fn of_project(&self, project_path: &str) -> Option<BrowserOverrides>;
}

impl BrowserSettings for ConfigManager {
    fn of_project(&self, project_path: &str) -> Option<BrowserOverrides> {
        browser_of(&self.load_project_overrides(Path::new(project_path))?)
    }
}

/// The settings of the browser in those of a project.
pub(crate) fn browser_of(overrides: &Values) -> Option<BrowserOverrides> {
    let browser = overrides.get("browser")?.as_object()?;
    let default_url = browser.get("defaultUrl").and_then(Value::as_str);
    Some(BrowserOverrides {
        enabled: browser.get("enabled").and_then(Value::as_bool),
        default_url: default_url.map(str::to_owned),
    })
}

/// `servedBuildFor`
pub trait ServedBuilds {
    fn of_task(&self, task_id: &str) -> Option<ServedBuild>;
}

impl ServedBuilds for DesignServes {
    fn of_task(&self, task_id: &str) -> Option<ServedBuild> {
        let build = self.served_build_for(task_id)?;
        match build.state {
            ServeState::Ready => Some(ServedBuild::Ready { url: build.url }),
            ServeState::Starting => Some(ServedBuild::Starting),
            _ => None,
        }
    }
}

/// The pages that are open, in panes and in hidden lanes. An owner is a task, a Command Terminal's slot or a Design
/// agent.
pub trait BrowserSurfaces {
    /// Whether this guest is there and not destroyed.
    fn is_live(&self, guest: GuestId) -> bool;

    /// `browserPaneRegistry.register`: the handle of the page.
    fn register(&self, surface: RegisterSurface) -> String;

    /// `browserPaneRegistry.unregisterByWebContentsId`
    fn unregister(&self, guest: GuestId, reason: PaneUnregisterReason);

    /// Whether a page lives on when this page of the app takes its pane out. In the original none does.
    fn lives_on(&self, _page: SenderPage, _guest: GuestId) -> bool {
        false
    }

    /// `browserPaneRegistry.getByWebContentsId`: the project and the owner of a page.
    fn owner_of(&self, guest: GuestId) -> Option<(Option<String>, String)>;

    /// `forgetAgentControl`: the user closed the owner's page, so its next one is theirs.
    fn forget_agent_control(&self, project_id: Option<&str>, owner: &str);

    /// `clearBrowserPaneReason`
    fn clear_reason(&self, owner: &str);

    /// `browserPaneRegistry.setVisibility`
    fn set_visibility(&self, guest: GuestId, visibility: BrowserPaneVisibility);

    /// `browserPaneRegistry.setWidgetSize`
    fn set_widget_size(&self, guest: GuestId, width: f64, height: f64);

    /// `getViewportOverride`
    fn viewport_override(&self, guest: GuestId) -> Option<ViewportOverride>;

    /// `releaseViewportOverride`. `None` for a guest that is gone.
    fn release_viewport(&self, guest: GuestId) -> Option<LocalBoxFuture<'static, ()>>;

    /// `noteAgentInputArmed`
    fn note_input_armed(&self, guest: GuestId);

    /// `offscreenSurfaces`
    fn offscreen(&self) -> Vec<BrowserOffscreenSurface>;

    /// `browserPaneRegistry.list`: the owner of each page, with why it stopped when it did (`guestCrashReason`).
    fn stopped(&self) -> Vec<(String, Option<String>)>;

    /// `browserPaneRegistry.getByTaskId`: the handles of an owner's pages.
    fn of_owner(&self, owner: &str, project_id: &str) -> Vec<(String, BrowserSurfaceKind)>;

    /// `destroyLane`: whether there was one.
    fn destroy_lane(&self, handle: &str) -> bool;

    /// `offscreenSurfaceUrl`: where an owner's hidden page is.
    fn offscreen_url(&self, owner: &str, project_id: &str) -> Option<String>;

    /// `relayLinkToPopOut`: whether the owner's browser has a window of its own, which goes there.
    fn relay_link(&self, project_id: &str, owner: &str, url: &str) -> bool;

    /// `forgetDesignBrowser`
    fn forget_design_browser(&self, task_id: &str);
}

/// What the browser keeps: addresses, layouts, notes on a page, and what its sites keep.
pub trait BrowserStores {
    /// `browserUrlStore.get`
    fn url(&self, project_path: &str, owner: &str) -> Option<String>;

    /// `browserUrlStore.set`
    fn set_url(&self, project_path: &str, owner: &str, url: &str);

    /// `browserUrlStore.clear`
    fn clear_url(&self, project_path: &str, owner: &str);

    /// `commandTerminalBrowserStore.get`
    fn terminal_state(&self, project_path: &str, slot: &str)
    -> Option<CommandTerminalBrowserState>;

    /// `commandTerminalBrowserStore.set`
    fn set_terminal_state(
        &self,
        project_path: &str,
        slot: &str,
        state: &CommandTerminalBrowserState,
    );

    /// `loadAnnotationDraft`
    fn load_draft(
        &self,
        project_path: &str,
        owner: &str,
    ) -> LocalBoxFuture<'static, Result<Option<Value>, Failure>>;

    /// `saveAnnotationDraft`
    fn save_draft(
        &self,
        project_path: &str,
        owner: &str,
        draft: &Value,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `saveAnnotationCapture`: the id of the capture.
    fn save_capture(
        &self,
        project_path: &str,
        owner: &str,
        png_base64: &str,
    ) -> LocalBoxFuture<'static, Result<String, Failure>>;

    /// `discardAnnotationDraft`. The owner can make a new one.
    fn discard_draft(
        &self,
        project_path: &str,
        owner: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `enumerateProjectPartitions`: the jars of a project, and the one that all share.
    fn partitions(&self, project_id: Option<&str>) -> Vec<String>;

    /// Empties a jar of what its sites keep, its cache and its sign-ins.
    fn empty_partition(&self, partition: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `syncJarFromIdentity`, for a page of the app that shows a browser page of this jar next. It begins with this call.
    fn sync_jar(
        &self,
        page: SenderPage,
        partition: &str,
        project_id: &str,
    ) -> LocalBoxFuture<'static, ()>;
}

/// Opens browser pages before the page of the app asks for them.
pub trait PagesAhead: Send + Sync {
    /// This page of the app asked for the sign-ins of a jar, and shows a browser page of the jar once it has them.
    fn open_ahead(&self, page: SenderPage, partition: &str);

    /// This page of the app takes its pane out. Whether the browser page lives on, because another window of its owner has
    /// it or is about to.
    fn lives_on(&self, page: SenderPage, guest: GuestId) -> bool;
}

/// The browser of the app: the real [`BrowserSurfaces`] and [`BrowserStores`].
#[derive(Clone)]
pub struct AppBrowser {
    pub registry: Arc<PaneRegistry>,
    pub lanes: Arc<LaneManager>,
    pub guests: Arc<Guests>,
    pub reasons: Arc<PaneReasons>,
    pub passkeys: Arc<PasskeyGuard>,
    pub crashes: Arc<GuestCrashes>,
    pub overrides: Arc<ViewportOverrides>,
    pub viewports: Arc<Viewports>,
    pub input: Arc<AgentInputSignal>,
    pub opener: Arc<PaneOpener>,
    pub design: Arc<DesignBrowser>,
    pub pop_outs: Arc<dyn PopOutWindows>,
    pub addresses: Arc<BrowserUrlStore>,
    pub layouts: Arc<CommandTerminalBrowserStore>,
    pub drafts: Arc<AnnotationDrafts>,
    pub saved_jars: Arc<dyn SavedJars>,
    pub seeder: Arc<JarSeeder>,
    pub panes: Arc<dyn PaneSystem>,
    pub ahead: Arc<dyn PagesAhead>,
}

impl BrowserSurfaces for AppBrowser {
    fn is_live(&self, guest: GuestId) -> bool {
        self.guests.live(guest).is_some()
    }

    fn register(&self, surface: RegisterSurface) -> String {
        let entry = self.registry.register(surface);
        if let Some((guest, project_id)) = self.guests.live(entry.guest).zip(entry.project_id) {
            guest.bind_owner(GuestOwner::new(&project_id, &entry.task_id));
        }
        entry.session_id
    }

    fn unregister(&self, guest: GuestId, reason: PaneUnregisterReason) {
        self.registry.unregister_guest(guest, reason);
    }

    fn lives_on(&self, page: SenderPage, guest: GuestId) -> bool {
        self.ahead.lives_on(page, guest)
    }

    fn owner_of(&self, guest: GuestId) -> Option<(Option<String>, String)> {
        let entry = self.registry.by_guest(guest)?;
        Some((entry.project_id, entry.task_id))
    }

    fn forget_agent_control(&self, project_id: Option<&str>, owner: &str) {
        self.passkeys.forget_agent_control(project_id, owner);
    }

    fn clear_reason(&self, owner: &str) {
        self.reasons.clear(owner);
    }

    fn set_visibility(&self, guest: GuestId, visibility: BrowserPaneVisibility) {
        self.registry.set_visibility(guest, visibility);
    }

    fn set_widget_size(&self, guest: GuestId, width: f64, height: f64) {
        self.registry.set_widget_size(guest, width, height);
    }

    fn viewport_override(&self, guest: GuestId) -> Option<ViewportOverride> {
        self.overrides.get(guest)
    }

    fn release_viewport(&self, guest: GuestId) -> Option<LocalBoxFuture<'static, ()>> {
        let guest = self.guests.live(guest)?;
        let viewports = self.viewports.clone();
        Some(Box::pin(async move { viewports.release(&guest).await }))
    }

    fn note_input_armed(&self, guest: GuestId) {
        self.input.note_armed(guest);
    }

    fn offscreen(&self) -> Vec<BrowserOffscreenSurface> {
        self.lanes.offscreen_surfaces()
    }

    fn stopped(&self) -> Vec<(String, Option<String>)> {
        let pages = self.registry.list().into_iter();
        pages
            .map(|page| (page.task_id.clone(), self.crashes.reason(page.guest)))
            .collect()
    }

    fn of_owner(&self, owner: &str, project_id: &str) -> Vec<(String, BrowserSurfaceKind)> {
        let pages = self.registry.by_task(owner, Some(project_id)).into_iter();
        pages.map(|page| (page.session_id, page.kind)).collect()
    }

    fn destroy_lane(&self, handle: &str) -> bool {
        self.lanes
            .destroy(handle, PaneUnregisterReason::LaneDestroyed)
    }

    fn offscreen_url(&self, owner: &str, project_id: &str) -> Option<String> {
        self.opener.offscreen_surface_url(owner, project_id)
    }

    fn relay_link(&self, project_id: &str, owner: &str, url: &str) -> bool {
        relay_link_to_pop_out(&*self.pop_outs, project_id, owner, url)
    }

    fn forget_design_browser(&self, task_id: &str) {
        self.design.forget(task_id);
    }
}

impl BrowserStores for AppBrowser {
    fn url(&self, project_path: &str, owner: &str) -> Option<String> {
        self.addresses.get(Path::new(project_path), owner)
    }

    fn set_url(&self, project_path: &str, owner: &str, url: &str) {
        self.addresses.set(Path::new(project_path), owner, url);
    }

    fn clear_url(&self, project_path: &str, owner: &str) {
        self.addresses.clear(Path::new(project_path), owner);
    }

    fn terminal_state(
        &self,
        project_path: &str,
        slot: &str,
    ) -> Option<CommandTerminalBrowserState> {
        self.layouts.get(Path::new(project_path), slot)
    }

    fn set_terminal_state(
        &self,
        project_path: &str,
        slot: &str,
        state: &CommandTerminalBrowserState,
    ) {
        self.layouts.set(Path::new(project_path), slot, state);
    }

    fn load_draft(
        &self,
        project_path: &str,
        owner: &str,
    ) -> LocalBoxFuture<'static, Result<Option<Value>, Failure>> {
        let loading = self.drafts.load(Path::new(project_path), owner);
        Box::pin(async { Ok(loading?.await?) })
    }

    fn save_draft(
        &self,
        project_path: &str,
        owner: &str,
        draft: &Value,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let saving = self.drafts.save(Path::new(project_path), owner, draft);
        Box::pin(async { Ok(saving?.await?) })
    }

    fn save_capture(
        &self,
        project_path: &str,
        owner: &str,
        png_base64: &str,
    ) -> LocalBoxFuture<'static, Result<String, Failure>> {
        let saving = self
            .drafts
            .save_capture(Path::new(project_path), owner, png_base64);
        Box::pin(async { Ok(saving?.await?) })
    }

    fn discard_draft(
        &self,
        project_path: &str,
        owner: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let discarding = self.drafts.discard(Path::new(project_path), owner, false);
        Box::pin(async { Ok(discarding?.await?) })
    }

    fn partitions(&self, project_id: Option<&str>) -> Vec<String> {
        // As in the original, jars that cannot be listed are none.
        let saved = self.saved_jars.saved().unwrap_or_default().into_iter();
        let names: Vec<String> = saved.map(|jar| jar.name).collect();
        project_partitions(project_id, &names)
    }

    fn empty_partition(&self, partition: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let name = partition.strip_prefix("persist:").unwrap_or(partition);
        let profile = ProfileName::from_jar(name);
        let (panes, seeder) = (self.panes.clone(), self.seeder.clone());
        let partition = partition.to_owned();
        Box::pin(async move {
            let profile = profile?;
            // While the seeder keeps the copies away, or one of them writes back what this empties.
            let emptying = async {
                panes.clear_profile(&profile).await?;
                Ok(())
            };
            seeder.empty(&partition, emptying).await
        })
    }

    fn sync_jar(
        &self,
        page: SenderPage,
        partition: &str,
        project_id: &str,
    ) -> LocalBoxFuture<'static, ()> {
        // First, so that the jar is asked through that page.
        self.ahead.open_ahead(page, partition);
        Box::pin(self.seeder.sync_from_identity(partition, Some(project_id)))
    }
}

impl fmt::Debug for AppBrowser {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AppBrowser").finish_non_exhaustive()
    }
}
