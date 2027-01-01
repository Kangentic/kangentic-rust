//! `browser.ts`: the messages of the browser that a task has beside its terminal.
//!
//! What the original does when it registers them is [`BrowserMessages::connect`]. One part of that is not here: the
//! browser of a Command Terminal ends with the terminal, for which the app installs `CommandTerminalBrowserCleanup` of
//! `kangentic-ipc-task-lifecycle`.
//!
//! The original also reports when a look for a live session fails (`terminal_slot_lookup`, `live_session_lookup`) and
//! when the sign-ins of a project cannot be copied (`jar_seed`). Here none of these can fail.

pub mod browser_payload;
mod capture;
pub mod captures;
pub(crate) mod hosts;
pub(crate) mod parts;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use futures_util::future::join_all;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_automations::app::PasteErrors;
use kangentic_automations::turn_end::turn_app::TerminalPaste;
use kangentic_browser_sessions::registry::guest_stores::{
    GuestId, ViewportMechanism, ViewportOverride, ViewportSize,
};
use kangentic_browser_sessions::registry::state_files::to_command_terminal_browser_state;
use kangentic_browser_sessions::registry::{
    BrowserSurfaceKind, MembershipSubscription, PaneUnregisterReason, RegisterSurface,
};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::SenderPage;
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_shared_domain::browser::{
    browser_crash_kind, browser_partition_for_owner, is_design_agent_browser_owner,
    parse_command_terminal_browser_owner,
};
use kangentic_shared_domain::command_terminal::is_command_terminal_slot_id;
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::find_live_command_terminal_session;
use kangentic_shared_types::{
    BrowserCrashKind, BrowserGetUrlsResult, BrowserOffscreenSurface, BrowserPaneRegisterInput,
    BrowserPaneVisibility, BrowserViewportOverride, BrowserViewportOverrideMeasured,
    BrowserViewportOverrideMechanism, BrowserViewportOverrideRequested,
    CommandTerminalBrowserState, Number, ipc,
};
use serde_json::{Value, json};

pub use self::capture::{CaptureFiles, DiskCaptures};
pub use self::parts::{
    AppBrowser, BrowserSettings, BrowserStores, BrowserSurfaces, PagesAhead, PaneSessions,
    ServedBuilds,
};
use crate::app::{AppState, Failure, HANDLER_STEP, MainWindow, Reports, Windows};
use crate::browser::browser_payload::is_valid_session_id;
use crate::tasks::task_detail_ownership::TaskDetails;

/// What says that an agent of this name took a paste, where there is something that can.
pub type PasteVerifierOf = dyn Fn(&str) -> Option<CommandVerifier>;

#[derive(Clone)]
pub struct BrowserParts {
    pub sessions: Rc<dyn PaneSessions>,
    pub surfaces: Rc<dyn BrowserSurfaces>,
    pub stores: Rc<dyn BrowserStores>,
    pub settings: Rc<dyn BrowserSettings>,
    pub builds: Rc<dyn ServedBuilds>,
    pub details: Rc<TaskDetails>,
    pub window: Rc<dyn MainWindow>,
    pub windows: Rc<dyn Windows>,
    pub app: Rc<dyn AppState>,
    pub repos: ProjectRepos,
    pub files: Rc<dyn CaptureFiles>,
    pub terminal: Rc<dyn TerminalPaste>,
    pub paste_errors: Rc<dyn PasteErrors>,
    /// `getSubmissionVerifier('paste')` of the agent with this name.
    pub paste_verifier: Rc<PasteVerifierOf>,
    pub reports: Rc<dyn Reports>,
    pub platform: Platform,
}

/// `registerBrowserHandlers`. The app has one.
pub struct BrowserMessages {
    parts: BrowserParts,
    /// `lastCrashedSurfacesKey`: what the windows were last told of pages that stopped.
    last_crashed: RefCell<BTreeMap<String, BrowserCrashKind>>,
    listening: RefCell<Option<MembershipSubscription>>,
}

/// `isGuestId`: a page gives its guests numbers from 1 on.
fn guest_id(value: Number) -> Option<GuestId> {
    let id = u32::try_from(value.as_i64()?).ok()?;
    (id > 0).then_some(id)
}

/// `toRendererOverride`: what the pane shows of it, without whose it is.
fn shown_override(value: ViewportOverride) -> BrowserViewportOverride {
    let sides = |ViewportSize { width, height }| (Number::new(width), Number::new(height));
    let (requested, measured) = (sides(value.requested), sides(value.measured));
    BrowserViewportOverride {
        mechanism: match value.mechanism {
            ViewportMechanism::DeviceEmulation => BrowserViewportOverrideMechanism::DeviceEmulation,
            ViewportMechanism::WindowResize => BrowserViewportOverrideMechanism::WindowResize,
            ViewportMechanism::LaneResize => BrowserViewportOverrideMechanism::LaneResize,
        },
        requested: BrowserViewportOverrideRequested {
            width: requested.0,
            height: requested.1,
        },
        measured: BrowserViewportOverrideMeasured {
            width: measured.0,
            height: measured.1,
        },
        device_scale_factor: Number::new(value.device_scale_factor),
        applied_at: value.applied_at,
    }
}

fn given(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.is_empty())
}

fn short(id: &str) -> &str {
    js::first_units(id, 8)
}

impl BrowserMessages {
    #[must_use]
    pub fn new(parts: BrowserParts) -> Self {
        Self {
            parts,
            last_crashed: RefCell::default(),
            listening: RefCell::default(),
        }
    }

    fn report(&self, error: &Failure, step: &'static str) {
        let tags = [("area", "browser"), ("step", step)];
        self.parts
            .reports
            .report(HANDLER_STEP, &**error, &tags, &[]);
    }

    fn now_ms(&self) -> i64 {
        let now = self.parts.repos.stamps.now().parse();
        now.unwrap_or_else(|_| jiff::Timestamp::now())
            .as_millisecond()
    }

    /// The folder of the project that is meant.
    fn project_path(&self, project_id: Option<&str>) -> Result<Option<String>, Failure> {
        Ok(given(self.parts.repos.context(project_id)?.project_path))
    }

    /// `writableDraftProjectPath`
    fn open_project_path(&self, project_id: Option<&str>) -> Result<String, Failure> {
        let project_path = self.project_path(project_id)?;
        Ok(project_path.ok_or_else(|| RefusalError::new("No project open"))?)
    }

    /// `isCommandTerminalSlotLive`
    fn is_slot_live(&self, project_id: &str, slot: &str) -> bool {
        find_live_command_terminal_session(&self.parts.sessions.list(), project_id, slot).is_some()
    }

    /// `BROWSER_ANNOTATIONS_LOAD`: the notes on a page that were not sent yet.
    ///
    /// # Errors
    /// When the id of the task is malformed or the file cannot be read.
    pub async fn load_draft(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Result<Option<Value>, Failure> {
        match self.project_path(project_id)? {
            Some(project_path) => self.parts.stores.load_draft(&project_path, task_id).await,
            None => Ok(None),
        }
    }

    /// `BROWSER_ANNOTATIONS_SAVE`
    ///
    /// # Errors
    /// A refusal without a project. Otherwise when something is malformed or the disk fails.
    pub async fn save_draft(
        &self,
        task_id: &str,
        draft: &Value,
        project_id: Option<&str>,
    ) -> Result<(), Failure> {
        let project_path = self.open_project_path(project_id)?;
        let saving = self.parts.stores.save_draft(&project_path, task_id, draft);
        saving.await
    }

    /// `BROWSER_ANNOTATIONS_SAVE_CAPTURE`: the id of the capture.
    ///
    /// # Errors
    /// See [`BrowserMessages::save_draft`].
    pub async fn save_draft_capture(
        &self,
        task_id: &str,
        png_base64: &str,
        project_id: Option<&str>,
    ) -> Result<String, Failure> {
        let project_path = self.open_project_path(project_id)?;
        let saving = self
            .parts
            .stores
            .save_capture(&project_path, task_id, png_base64);
        saving.await
    }

    /// `BROWSER_ANNOTATIONS_DISCARD`
    ///
    /// # Errors
    /// When the id of the task is malformed or the disk fails.
    pub async fn discard_draft(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Result<(), Failure> {
        match self.project_path(project_id)? {
            Some(project_path) => {
                self.parts
                    .stores
                    .discard_draft(&project_path, task_id)
                    .await
            }
            None => Ok(()),
        }
    }

    /// `BROWSER_URL_GET`: where a pane opens. A hidden page of the task is ahead of the saved address, because the
    /// pane takes its place.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn urls(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Result<BrowserGetUrlsResult, Failure> {
        let parts = &self.parts;
        let context = parts.repos.context(project_id)?;
        let (Some(project_path), Some(project_id)) =
            (given(context.project_path), context.project_id)
        else {
            return Ok(BrowserGetUrlsResult {
                project_default: None,
                task_override: None,
            });
        };
        let settings = parts.settings.of_project(&project_path);
        let hidden = parts.surfaces.offscreen_url(task_id, &project_id);
        Ok(BrowserGetUrlsResult {
            project_default: settings.and_then(|browser| browser.default_url),
            task_override: hidden.or_else(|| parts.stores.url(&project_path, task_id)),
        })
    }

    /// `BROWSER_URL_SET_TASK`
    ///
    /// # Errors
    /// A refusal without a project or an address. Otherwise when the projects cannot be read.
    pub fn set_task_url(
        &self,
        task_id: &str,
        url: &str,
        project_id: Option<&str>,
    ) -> Result<(), Failure> {
        let project_path = self.open_project_path(project_id)?;
        if url.is_empty() {
            return Err(RefusalError::new("URL is required").into());
        }
        self.parts.stores.set_url(&project_path, task_id, url);
        Ok(())
    }

    /// `BROWSER_URL_CLEAR_TASK`
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn clear_task_url(&self, task_id: &str, project_id: Option<&str>) -> Result<(), Failure> {
        if let Some(project_path) = self.project_path(project_id)? {
            self.parts.stores.clear_url(&project_path, task_id);
        }
        Ok(())
    }

    /// `BROWSER_CLEAR_STORAGE`: empties every jar of the open project, and the one that all share.
    ///
    /// # Errors
    /// The first jar that cannot be emptied. The original says so before the others are done.
    pub async fn clear_storage(&self) -> Result<(), Failure> {
        let parts = &self.parts;
        let partitions = parts.stores.partitions(parts.repos.open.id().as_deref());
        let emptied = partitions
            .iter()
            .map(|partition| parts.stores.empty_partition(partition));
        join_all(emptied).await.into_iter().collect()
    }

    /// `BROWSER_JAR_ENSURE`: brings the project's sign-ins to a task's jar before its page opens. A pane without a
    /// project has the shared jar, which needs none. `page` is the page of the app that asks.
    pub async fn ensure_jar(&self, page: SenderPage, task_id: &str, project_id: Option<&str>) {
        let project_id = project_id.filter(|id| !id.is_empty() && !task_id.is_empty());
        if let Some(project_id) = project_id {
            let partition = browser_partition_for_owner(Some(project_id), Some(task_id));
            self.parts
                .stores
                .sync_jar(page, &partition, project_id)
                .await;
        }
    }

    /// `BROWSER_PANE_REGISTER`
    ///
    /// # Errors
    /// When the id of the session or of the page is malformed.
    pub fn register_pane(&self, input: BrowserPaneRegisterInput) -> Result<(), Failure> {
        let surfaces = &self.parts.surfaces;
        if !is_valid_session_id(&input.session_id) {
            return Err("registerPane received a malformed sessionId".into());
        }
        if input.web_contents_id.as_i64().is_none_or(|id| id <= 0) {
            return Err("registerPane received an invalid webContentsId".into());
        }
        let guest = guest_id(input.web_contents_id).filter(|guest| surfaces.is_live(*guest));
        // A page can close itself before its window hears of it.
        let Some(guest) = guest else {
            tracing::info!(
                "[browser-pane] refused register wc={} task={} (guest gone)",
                input.web_contents_id,
                short(&input.task_id)
            );
            return Ok(());
        };
        // The window's idea of the project can be behind.
        let project_id = self.parts.sessions.project_of(&input.session_id);
        let handle = surfaces.register(RegisterSurface {
            owner_session_id: Some(input.session_id.clone()),
            task_id: input.task_id.clone(),
            project_id: project_id.or_else(|| input.project_id.clone()),
            guest,
            url: input.url,
            handle: None,
            kind: None,
            visibility: input.visibility,
        });
        if let Some(project_id) = given(input.project_id) {
            tracing::info!(
                "[browser-pane] pane bound partition={} task={} owner={} handle={handle} wc={guest}",
                browser_partition_for_owner(Some(&project_id), Some(&input.task_id)),
                short(&input.task_id),
                short(&input.session_id)
            );
        }
        Ok(())
    }

    /// `BROWSER_PANE_UNREGISTER`
    pub fn unregister_pane(&self, page: SenderPage, guest: Number) {
        if let Some(guest) = guest_id(guest)
            && !self.parts.surfaces.lives_on(page, guest)
        {
            let reason = PaneUnregisterReason::RendererUnmount;
            self.parts.surfaces.unregister(guest, reason);
        }
    }

    /// `BROWSER_PANE_USER_CLOSE`: comes before the pane goes, so that its agent hears who closed it.
    pub fn close_pane(&self, guest: Number) {
        let Some(guest) = guest_id(guest) else {
            return;
        };
        let surfaces = &self.parts.surfaces;
        let (project_id, owner) = surfaces.owner_of(guest).unzip();
        let owner = given(owner);
        if let Some(owner) = &owner {
            surfaces.clear_reason(owner);
            // Who closes a page takes it back.
            surfaces.forget_agent_control(project_id.flatten().as_deref(), owner);
        }
        surfaces.unregister(guest, PaneUnregisterReason::UserClosed);
        // Two windows can show the pane of one Command Terminal.
        let owner = owner.as_deref();
        if let Some((owner, terminal)) =
            owner.and_then(|owner| Some((owner, parse_command_terminal_browser_owner(owner)?)))
        {
            let values = [json!(terminal.project_id), json!([owner])];
            self.parts
                .windows
                .broadcast(ipc::BROWSER_PANE_CLOSE_REQUEST, &values);
        }
    }

    /// `BROWSER_PANE_VISIBILITY`
    pub fn set_pane_visibility(&self, guest: Number, visibility: BrowserPaneVisibility) {
        if let Some(guest) = guest_id(guest) {
            self.parts.surfaces.set_visibility(guest, visibility);
        }
    }

    /// `BROWSER_PANE_WIDGET_SIZE`: how large the pane is on the screen.
    pub fn set_pane_widget_size(&self, guest: Number, width: Number, height: Number) {
        let (width, height) = (width.get(), height.get());
        if let Some(guest) = guest_id(guest)
            && width.is_finite()
            && height.is_finite()
        {
            self.parts.surfaces.set_widget_size(guest, width, height);
        }
    }

    /// `BROWSER_VIEWPORT_GET`: the size that an agent gave a page, for a pane that was not there then.
    #[must_use]
    pub fn viewport_override(&self, guest: Number) -> Option<BrowserViewportOverride> {
        let value = self.parts.surfaces.viewport_override(guest_id(guest)?);
        value.map(shown_override)
    }

    /// `BROWSER_VIEWPORT_CLEAR`: the user takes the size back. It does not wait for the agent, and no setting forbids
    /// it.
    pub async fn clear_viewport(&self, guest: Number) -> bool {
        let guest = guest_id(guest);
        let releasing = guest.and_then(|guest| self.parts.surfaces.release_viewport(guest));
        match releasing {
            Some(releasing) => {
                releasing.await;
                true
            }
            None => false,
        }
    }

    /// `BROWSER_AGENT_INPUT_ARMED`: the window of a page knows that an agent types now.
    pub fn input_armed(&self, guest: Number) {
        if let Some(guest) = guest_id(guest) {
            self.parts.surfaces.note_input_armed(guest);
        }
    }

    /// `BROWSER_OFFSCREEN_SURFACES_GET`
    #[must_use]
    pub fn offscreen_surfaces(&self) -> Vec<BrowserOffscreenSurface> {
        self.parts.surfaces.offscreen()
    }

    /// `BROWSER_CRASHED_SURFACES_GET`, `crashedSurfaces`: whose pages stopped, and why. No window shows the page of a
    /// Design agent.
    #[must_use]
    pub fn crashed_surfaces(&self) -> IndexMap<String, BrowserCrashKind> {
        let pages = self.parts.surfaces.stopped().into_iter();
        let stopped = pages.filter(|(owner, _)| !is_design_agent_browser_owner(owner));
        stopped
            .filter_map(|(owner, reason)| Some((owner, browser_crash_kind(Some(&reason?)))))
            .collect()
    }

    /// `BROWSER_COMMAND_TERMINAL_STATE_GET`: how the browser of a slot was laid out.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn terminal_state(
        &self,
        project_id: &str,
        slot: &str,
    ) -> Result<Option<CommandTerminalBrowserState>, Failure> {
        if project_id.is_empty() || !is_command_terminal_slot_id(slot) {
            return Ok(None);
        }
        let project_path = self.project_path(Some(project_id))?;
        Ok(project_path
            .and_then(|project_path| self.parts.stores.terminal_state(&project_path, slot)))
    }

    /// `BROWSER_COMMAND_TERMINAL_STATE_SET`. A slot without a terminal saves nothing: its window can hear late that
    /// the terminal ended, and the next one would get this layout.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn set_terminal_state(
        &self,
        project_id: &str,
        slot: &str,
        state: &Value,
    ) -> Result<(), Failure> {
        let is_slot = !project_id.is_empty() && is_command_terminal_slot_id(slot);
        let state = to_command_terminal_browser_state(state);
        let Some(state) = state.filter(|_| is_slot && self.is_slot_live(project_id, slot)) else {
            return Ok(());
        };
        if let Some(project_path) = self.project_path(Some(project_id))? {
            self.parts
                .stores
                .set_terminal_state(&project_path, slot, &state);
        }
        Ok(())
    }

    /// `BROWSER_OFFSCREEN_CLOSE`: the user closes the hidden page of a task. Answers whether there was one.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn close_offscreen(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Result<bool, Failure> {
        let Some(project_id) = self.parts.repos.context(project_id)?.project_id else {
            return Ok(false);
        };
        let surfaces = &self.parts.surfaces;
        let mut is_closed = false;
        for (handle, kind) in surfaces.of_owner(task_id, &project_id) {
            is_closed |= kind == BrowserSurfaceKind::Lane && surfaces.destroy_lane(&handle);
        }
        if is_closed {
            surfaces.clear_reason(task_id);
            surfaces.forget_agent_control(Some(&project_id), task_id);
        }
        Ok(is_closed)
    }

    /// `BROWSER_POP_OUT_NAVIGATE`: a link that the user clicked, for a browser that has a window of its own.
    #[must_use]
    pub fn navigate_pop_out(&self, project_id: &str, owner: &str, url: &str) -> bool {
        self.parts.surfaces.relay_link(project_id, owner, url)
    }
}

impl fmt::Debug for BrowserParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BrowserParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for BrowserMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BrowserMessages")
            .finish_non_exhaustive()
    }
}
