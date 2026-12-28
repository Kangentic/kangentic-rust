//! Moves the caller's pane into a window of its own, and back.
//!
//! The page moves as it is, where the window's program can do that, and keeps its handle. In the original, and where
//! it cannot, a move is a new page: the old one goes and its handle is dead. So each move waits for the pane that the
//! other window registers, drives it once, and answers with its handle.

use std::sync::Arc;
use std::time::Duration;

use kangentic_shared_domain::browser::{
    is_design_agent_browser_owner, parse_command_terminal_browser_owner,
};
use kangentic_shared_types::{BrowserPaneOpenPurpose, BrowserPaneVisibility};
use serde::Serialize;

use crate::app_windows::AppWindow;
use crate::guest_stores::{GuestId, ViewportSize};
use crate::pane_driver::{DriveRefusal, capability_gate};
use crate::pane_opener::{OpenPaneInput, PANE_OPEN_TIMEOUT, PaneCaller, PaneOpener};
use crate::pop_out::PopOutOwner;
use crate::registry::{AwaitedPane, BrowserPaneEntry, BrowserPaneStatus, BrowserSurfaceKind};
use crate::viewport::{ViewportRequest, Viewports, WindowAnchor, display_for_window};

/// Not this page, unless it has moved since.
const fn as_it_is(entry: &BrowserPaneEntry) -> (GuestId, u32) {
    (entry.guest, entry.moves)
}

/// A window has to be made, load the app's own page and mount the pane.
const DETACH_TIMEOUT: Duration = Duration::from_secs(20);

const DETACHED_NOTE: &str = "The page RELOADED into a new window, so this is a fresh document: sessionStorage and \
     in-memory state are gone and any earlier surface handle is dead. Cookies and localStorage carried over. Use the \
     sessionId returned here from now on.";

const DOCKED_NOTE: &str = "The page RELOADED back into the task window, so this is a fresh document: sessionStorage \
     and in-memory state are gone and the detached window's handle is dead. Use the sessionId returned here from now \
     on.";

const DETACHED_WHOLE_NOTE: &str = "The page moved into the new window as it was: it did NOT reload, so its document, \
     sessionStorage and in-memory state are still there, and its surface handle stays the same.";

const DOCKED_WHOLE_NOTE: &str = "The page moved back into the task window as it was: it did NOT reload, so its \
     document, sessionStorage and in-memory state are still there, and its surface handle stays the same.";

#[derive(Debug, Clone)]
pub struct DetachPaneInput {
    pub caller: PaneCaller,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub maximized: bool,
    pub position: Option<WindowAnchor>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetachPaneData {
    pub moved: bool,
    pub pane: BrowserPaneStatus,
    pub session_id: String,
    /// What the page measured, when a size or a place was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewport: Option<ViewportSize>,
    pub display: Option<ViewportSize>,
    pub note: &'static str,
}

fn refusal(kind: &'static str, detail: impl Into<String>) -> DriveRefusal {
    DriveRefusal::new(kind, detail)
}

fn describe_recovered(pane: &BrowserPaneStatus) -> String {
    let handle = &pane.session_id;
    if pane.kind == BrowserSurfaceKind::Lane {
        return format!("offscreen as {handle}, which the user cannot see");
    }
    match pane.visibility {
        BrowserPaneVisibility::Offscreen => {
            format!("offscreen as {handle}, which the user cannot see")
        }
        BrowserPaneVisibility::Hidden => {
            format!("back in the task window as {handle}, hidden behind the terminal")
        }
        BrowserPaneVisibility::Parked => {
            format!("back in the task window as {handle}, which is closed")
        }
        BrowserPaneVisibility::Showing => format!("back in the task window as {handle}"),
    }
}

pub struct PaneDetacher {
    opener: Arc<PaneOpener>,
    viewports: Arc<Viewports>,
}

impl PaneDetacher {
    #[must_use]
    pub const fn new(opener: Arc<PaneOpener>, viewports: Arc<Viewports>) -> Self {
        Self { opener, viewports }
    }

    /// The pane that registers after the ones in `previous`, once an agent can drive it.
    async fn successor(
        &self,
        caller: &PaneCaller,
        owner: &str,
        previous: Vec<(GuestId, u32)>,
        limit: Duration,
        timed_out: String,
    ) -> Result<BrowserPaneStatus, DriveRefusal> {
        let awaited = AwaitedPane {
            task_id: owner.to_owned(),
            project_id: caller.project_id.clone(),
            exclude: previous,
        };
        let registered = self
            .opener
            .parts
            .registry
            .wait_for_live_pane(&awaited, limit)
            .await;
        let entry = registered.ok_or_else(|| refusal("detach-timeout", timed_out))?;
        let pane = self.opener.prove(caller, &entry.session_id).await?;
        pane.ok_or_else(|| {
            refusal(
                "pane-destroyed",
                "The Browser pane closed immediately after moving. Retry.",
            )
        })
    }

    /// Takes the window down again and says where the pane is now.
    async fn abandon(
        &self,
        caller: &PaneCaller,
        window: &PopOutOwner,
        previous: (GuestId, u32),
        cause: DriveRefusal,
    ) -> DriveRefusal {
        let parts = &self.opener.parts;
        let (registry, owner) = (&parts.registry, window.owner_key.as_str());
        let mut gone = vec![previous];
        let is_previous = |entry: &BrowserPaneEntry| entry.guest == previous.0;
        // The user may have closed it meanwhile, and then the pane there now is the task window's.
        if parts.pop_outs.window_for(window).is_some() {
            let panes = registry.by_task(owner, Some(&caller.project_id));
            // One that has moved there moves back.
            gone.extend(
                panes
                    .iter()
                    .filter(|entry| is_previous(entry))
                    .map(as_it_is),
            );
            let detached: Vec<_> = panes
                .into_iter()
                .filter(|entry| entry.kind == BrowserSurfaceKind::Pane && !is_previous(entry))
                .collect();
            if !detached.is_empty() {
                // Or a hidden page would take the place of the one that goes.
                let handles: Vec<_> = detached
                    .iter()
                    .map(|entry| entry.session_id.as_str())
                    .collect();
                registry.mark_deliberate_close(&handles);
            }
            gone.extend(detached.iter().map(as_it_is));
            parts.pop_outs.close(window);
        }
        let closed = format!("{} The detached window was closed", cause.detail);
        let timed_out = "The pane did not come back into the task window.".to_owned();
        let returned = self.successor(caller, owner, gone, PANE_OPEN_TIMEOUT, timed_out);
        if let Ok(pane) = returned.await {
            if is_previous(&pane) {
                return refusal(
                    cause.kind,
                    format!(
                        "{closed}, so the pane is {}. The page did not reload, and its surface handle stays the same.",
                        describe_recovered(&pane)
                    ),
                );
            }
            return refusal(
                cause.kind,
                format!(
                    "{closed}, so the pane is {}. The page reloaded, and any earlier surface handle is dead: use {} \
                     from now on.",
                    describe_recovered(&pane),
                    pane.session_id
                ),
            );
        }
        let reason = parts.reasons.get(owner);
        let opening = self.opener.open(OpenPaneInput {
            caller: caller.clone(),
            url: None,
            purpose: reason
                .as_ref()
                .map_or(BrowserPaneOpenPurpose::ForUser, |given| given.purpose),
            reason: reason.map(|given| given.reason).unwrap_or_default(),
            for_capture: false,
        });
        let failed = match opening.await {
            Ok(opened) => {
                return refusal(
                    cause.kind,
                    format!(
                        "{closed}, and your task's Browser surface is {}. Any earlier surface handle is dead: use {} \
                         from now on.",
                        describe_recovered(&opened.pane),
                        opened.pane.session_id
                    ),
                );
            }
            Err(failed) => failed,
        };
        let remaining = registry
            .by_task(owner, Some(&caller.project_id))
            .iter()
            .filter_map(|entry| registry.status(&entry.session_id))
            .find(|pane| pane.alive);
        let detail = match remaining {
            Some(pane) => format!(
                "{closed}, and your task's Browser surface is {}. Use {} from now on.",
                describe_recovered(&pane),
                pane.session_id
            ),
            None => format!(
                "{closed}, but no Browser surface came back for this task ({}: {}). Call kangentic_browser_open_pane \
                 to open one.",
                failed.kind, failed.detail
            ),
        };
        refusal(cause.kind, detail)
    }

    /// Moves the caller's pane into a window of its own. One that is there already is only sized.
    ///
    /// # Errors
    /// With what the agent reads, which names the pane it has now.
    pub async fn pop_out(&self, input: DetachPaneInput) -> Result<DetachPaneData, DriveRefusal> {
        let (caller, parts) = (&input.caller, &self.opener.parts);
        let owner = caller.owner()?;
        let project = caller.project_id.as_str();
        capability_gate(caller.capability, &caller.config)?;
        if is_design_agent_browser_owner(owner) {
            return Err(refusal(
                "pop-out-unavailable",
                "Your browser is a hidden page of your own, so it has no window to detach. Use \
                 kangentic_browser_set_viewport to size it.",
            ));
        }
        if parse_command_terminal_browser_owner(owner).is_some()
            && parts.pop_outs.has_command_terminal(project)
        {
            return Err(refusal(
                "pop-out-unavailable",
                "Your Command Terminal panel is already in a window of its own, and your Browser pane is in it. \
                 Resize that window, or use kangentic_browser_set_viewport, instead.",
            ));
        }
        let window_owner = PopOutOwner {
            project_id: project.to_owned(),
            owner_key: owner.to_owned(),
        };
        let pane = self.opener.live_pane(owner, project);
        if parts.pop_outs.window_for(&window_owner).is_some() {
            let pane = pane.and_then(|entry| parts.registry.status(&entry.session_id));
            let pane = pane.ok_or_else(|| {
                refusal(
                    "pane-destroyed",
                    "A detached Browser window is open for this task but holds no page. Call kangentic_browser_dock \
                     to close it and bring the pane back into the task window, then retry.",
                )
            })?;
            return self.size(&input, &window_owner, pane).await;
        }
        let previous = pane.ok_or_else(|| {
            refusal(
                "no-pane-open",
                "This task has no Browser pane to detach. Call kangentic_browser_open_pane first, then detach it.",
            )
        })?;
        // The new page is guarded before its first load.
        parts
            .passkeys
            .mark_agent_control(Some(project), Some(owner));
        let window = parts.pop_outs.open(&window_owner).map_err(|error| {
            refusal(
                "detach-failed",
                format!("Could not open the detached Browser window: {error}"),
            )
        })?;
        let window = window.ok_or_else(|| {
            refusal(
                "detach-failed",
                "The detached Browser window could not be opened.",
            )
        })?;
        if input.maximized {
            window.maximize();
        }
        let timed_out = format!(
            "The detached Browser window's pane did not come up within {}s.",
            DETACH_TIMEOUT.as_secs()
        );
        let ready = self.successor(
            caller,
            owner,
            vec![as_it_is(&previous)],
            DETACH_TIMEOUT,
            timed_out,
        );
        let sized = match ready.await {
            Ok(pane) => self.size(&input, &window_owner, pane).await,
            Err(cause) => Err(cause),
        };
        match sized {
            Ok(data) => Ok(DetachPaneData {
                moved: true,
                note: if data.pane.guest == previous.guest {
                    DETACHED_WHOLE_NOTE
                } else {
                    DETACHED_NOTE
                },
                ..data
            }),
            Err(cause) => Err(self
                .abandon(caller, &window_owner, as_it_is(&previous), cause)
                .await),
        }
    }

    async fn size(
        &self,
        input: &DetachPaneInput,
        window: &PopOutOwner,
        pane: BrowserPaneStatus,
    ) -> Result<DetachPaneData, DriveRefusal> {
        let window = self.opener.parts.pop_outs.window_for(window);
        let mut data = DetachPaneData {
            moved: false,
            session_id: pane.session_id.clone(),
            pane,
            viewport: None,
            display: window
                .and_then(|window| display_for_window(window.as_ref() as &dyn AppWindow)),
            note: "A detached Browser window was already open for this task.",
        };
        if input.width.is_none() && input.height.is_none() && input.position.is_none() {
            return Ok(data);
        }
        let request = ViewportRequest {
            width: input.width,
            height: input.height,
            position: input.position,
            ..ViewportRequest::default()
        };
        let (viewports, session) = (Arc::clone(&self.viewports), input.caller.session_id.clone());
        let sizing = self.opener.parts.driver.with_guest(
            input.caller.drive(&data.session_id),
            move |guest, entry| async move {
                let sized = viewports
                    .apply(&guest, &entry, request, session.as_deref())
                    .await?;
                Ok(sized.viewport)
            },
        );
        data.viewport = Some(sizing.await?);
        Ok(data)
    }

    /// Closes the caller's window, and waits for the pane in the task window.
    ///
    /// # Errors
    /// With what the agent reads.
    pub async fn dock(&self, caller: &PaneCaller) -> Result<DetachPaneData, DriveRefusal> {
        let parts = &self.opener.parts;
        let owner = caller.owner()?;
        let project = caller.project_id.as_str();
        capability_gate(caller.capability, &caller.config)?;
        if is_design_agent_browser_owner(owner) {
            return Err(refusal(
                "not-detached",
                "Your browser is a hidden page of your own, so it is in no window and there is nothing to dock.",
            ));
        }
        let window = PopOutOwner {
            project_id: project.to_owned(),
            owner_key: owner.to_owned(),
        };
        if parts.pop_outs.window_for(&window).is_none() {
            return Err(refusal(
                "not-detached",
                "This task's Browser pane is not in a detached window, so there is nothing to dock.",
            ));
        }
        let detached = self.opener.live_pane(owner, project);
        parts
            .passkeys
            .mark_agent_control(Some(project), Some(owner));
        parts.pop_outs.close(&window);
        let timed_out = format!(
            "The Browser pane did not come back into the task window within {}s. It may be that the task's detail \
             window is closed; call kangentic_browser_open_pane to bring it back.",
            DETACH_TIMEOUT.as_secs()
        );
        let previous = detached.as_ref().map(as_it_is).into_iter().collect();
        let pane = self
            .successor(caller, owner, previous, DETACH_TIMEOUT, timed_out)
            .await?;
        let is_whole = detached.is_some_and(|before| before.guest == pane.guest);
        Ok(DetachPaneData {
            moved: true,
            session_id: pane.session_id.clone(),
            pane,
            viewport: None,
            display: None,
            note: if is_whole {
                DOCKED_WHOLE_NOTE
            } else {
                DOCKED_NOTE
            },
        })
    }
}
