//! `command-terminal-browser.ts`: the browser of a Command Terminal's slot ends with the terminal, and stays through a
//! restart in the same slot.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{LocalBoxFuture, join};
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_browser_sessions::drive::passkeys::PasskeyGuard;
use kangentic_browser_sessions::drive::throttle::Throttles;
use kangentic_browser_sessions::drive::viewport::Viewports;
use kangentic_browser_sessions::lanes::LaneManager;
use kangentic_browser_sessions::pane::annotation_drafts::AnnotationDrafts;
use kangentic_browser_sessions::pane::pane_reasons::PaneReasons;
use kangentic_browser_sessions::registry::state_files::{
    BrowserUrlStore, CommandTerminalBrowserStore,
};
use kangentic_browser_sessions::registry::{
    BrowserSurfaceKind, PaneRegistry, PaneUnregisterReason,
};
use kangentic_retrieval_index::shell_pane_service::ShellPaneService;
use kangentic_shared_domain::browser::command_terminal_browser_owner;
use kangentic_shared_domain::sessions::{
    find_live_command_terminal_session, is_command_terminal_session,
};
use kangentic_shared_types::Session;
use kangentic_workflows::agent::agent_app::Background;

use crate::app::{
    AppState, Failure, HANDLER_STEP, Listening, MainWindow, Reports, SessionEvents, Sessions,
};
use crate::projects::project_repos::ProjectRepos;
use crate::tasks::task_windows::PopOutWindows;

/// How long a slot may stay empty after its terminal ended to start again.
pub const RESPAWN_SETTLE: Duration = Duration::from_secs(5);

/// What the browser of a slot is made of. `owner_key` is the slot's, as [`command_terminal_browser_owner`] writes it.
pub trait TerminalBrowsers {
    /// `endCommandTerminalShellPane`
    fn end_shell_pane(
        &self,
        project_id: &str,
        slot: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `browserPaneRegistry.getByTaskId`: the pages the slot has, by their handles.
    fn surfaces(&self, owner_key: &str, project_id: &str) -> Vec<(String, BrowserSurfaceKind)>;

    /// `browserPaneRegistry.markDeliberateClose`
    fn mark_deliberate_close(&self, handles: &[String]);

    /// `destroyLanesForTask`
    fn destroy_lanes(&self, owner_key: &str);

    /// `forgetAgentControl`
    fn forget_agent_control(&self, project_id: &str, owner_key: &str);

    /// `browserPaneRegistry.forgetIdleClose`
    fn forget_idle_close(&self, owner_key: &str);

    /// `clearBrowserPaneReason`
    fn clear_reason(&self, owner_key: &str);

    /// `releaseViewportOverridesForSession` and `releaseThrottlesForSession`, at the same time.
    fn release_pages(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `browserUrlStore.clear`
    ///
    /// # Errors
    /// When it cannot be written.
    fn clear_address(&self, project_path: &str, owner_key: &str) -> Result<(), Failure>;

    /// `commandTerminalBrowserStore.clear`
    ///
    /// # Errors
    /// When it cannot be written.
    fn clear_layout(&self, project_path: &str, slot: &str) -> Result<(), Failure>;

    /// `discardAnnotationDraft`, for a session that is over.
    fn discard_draft(
        &self,
        project_path: &str,
        owner_key: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

/// The real [`TerminalBrowsers`].
#[derive(Clone)]
pub struct SlotBrowsers {
    pub shells: ShellPaneService,
    pub registry: Arc<PaneRegistry>,
    pub lanes: Arc<LaneManager>,
    pub reasons: Arc<PaneReasons>,
    pub passkeys: Arc<PasskeyGuard>,
    pub viewports: Arc<Viewports>,
    pub throttles: Arc<Throttles>,
    pub addresses: Arc<BrowserUrlStore>,
    pub layouts: Arc<CommandTerminalBrowserStore>,
    pub drafts: Arc<AnnotationDrafts>,
}

impl TerminalBrowsers for SlotBrowsers {
    fn end_shell_pane(
        &self,
        project_id: &str,
        slot: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (shells, project_id, slot) =
            (self.shells.clone(), project_id.to_owned(), slot.to_owned());
        Box::pin(async move { Ok(shells.end_of_command_terminal(&project_id, &slot).await?) })
    }

    fn surfaces(&self, owner_key: &str, project_id: &str) -> Vec<(String, BrowserSurfaceKind)> {
        let entries = self
            .registry
            .by_task(owner_key, Some(project_id))
            .into_iter();
        entries
            .map(|entry| (entry.session_id, entry.kind))
            .collect()
    }

    fn mark_deliberate_close(&self, handles: &[String]) {
        self.registry.mark_deliberate_close(handles);
    }

    fn destroy_lanes(&self, owner_key: &str) {
        self.lanes
            .destroy_for_owner(owner_key, PaneUnregisterReason::LaneDestroyed);
    }

    fn forget_agent_control(&self, project_id: &str, owner_key: &str) {
        self.passkeys
            .forget_agent_control(Some(project_id), owner_key);
    }

    fn forget_idle_close(&self, owner_key: &str) {
        self.registry.forget_idle_close(owner_key);
    }

    fn clear_reason(&self, owner_key: &str) {
        self.reasons.clear(owner_key);
    }

    fn release_pages(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (viewports, throttles) = (self.viewports.clone(), self.throttles.clone());
        let session_id = session_id.to_owned();
        Box::pin(async move {
            join(
                viewports.release_for_session(&session_id),
                throttles.release_for_session(&session_id),
            )
            .await;
            Ok(())
        })
    }

    fn clear_address(&self, project_path: &str, owner_key: &str) -> Result<(), Failure> {
        self.addresses.clear(Path::new(project_path), owner_key);
        Ok(())
    }

    fn clear_layout(&self, project_path: &str, slot: &str) -> Result<(), Failure> {
        self.layouts.clear(Path::new(project_path), slot);
        Ok(())
    }

    fn discard_draft(
        &self,
        project_path: &str,
        owner_key: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let discarding = self
            .drafts
            .discard(Path::new(project_path), owner_key, true);
        Box::pin(async { Ok(discarding?.await?) })
    }
}

/// What the start of a terminal knows (`CommandTerminalBrowserCleanupHooks`).
pub trait TerminalStarts {
    /// `isRestorableAfterHostLoss`: whether the app brings this terminal back by itself.
    fn will_restore(&self, session: &Session) -> bool;

    /// `isCommandTerminalSlotStarting`
    fn is_slot_starting(&self, project_id: &str, slot: &str) -> bool;
}

#[derive(Clone)]
pub struct CommandTerminalBrowserParts {
    pub sessions: Rc<dyn Sessions>,
    pub events: Rc<dyn SessionEvents>,
    pub starts: Rc<dyn TerminalStarts>,
    pub browsers: Rc<dyn TerminalBrowsers>,
    pub window: Rc<dyn MainWindow>,
    pub pop_outs: Rc<dyn PopOutWindows>,
    pub repos: ProjectRepos,
    pub app: Rc<dyn AppState>,
    pub reports: Rc<dyn Reports>,
    pub background: Rc<dyn Background>,
    pub timers: Rc<Timers>,
}

pub struct CommandTerminalBrowserCleanup {
    parts: CommandTerminalBrowserParts,
    /// `respawningSessionIds`: terminals that end to start again.
    respawning: RefCell<HashSet<String>>,
    /// `pendingRespawnChecks`, by the slot's owner key.
    checks: RefCell<HashMap<String, TimerId>>,
    listening: RefCell<Option<Listening>>,
}

/// A slot, and the terminal that ended in it.
#[derive(Clone)]
struct EndedSlot {
    project_id: String,
    slot: String,
    session_id: String,
}

impl EndedSlot {
    fn owner_key(&self) -> String {
        command_terminal_browser_owner(&self.project_id, &self.slot)
    }
}

impl CommandTerminalBrowserCleanup {
    /// `installCommandTerminalBrowserCleanup`
    #[must_use]
    pub fn install(parts: CommandTerminalBrowserParts) -> Rc<Self> {
        let events = parts.events.clone();
        let cleanup = Rc::new(Self {
            parts,
            respawning: RefCell::default(),
            checks: RefCell::default(),
            listening: RefCell::default(),
        });
        let listener = Rc::downgrade(&cleanup);
        let listening = events.on_removed(Rc::new(move |session_id, session| {
            if let Some(cleanup) = listener.upgrade() {
                cleanup.ended(session_id, session);
            }
        }));
        *cleanup.listening.borrow_mut() = Some(listening);
        cleanup
    }

    /// `markCommandTerminalRespawn`: this terminal ends to start again in its slot.
    pub fn mark_respawn(&self, session_id: &str) {
        self.respawning.borrow_mut().insert(session_id.to_owned());
    }

    /// `forgetCommandTerminalRespawn`
    pub fn forget_respawn(&self, session_id: &str) {
        self.respawning.borrow_mut().remove(session_id);
    }

    fn ended(self: &Rc<Self>, session_id: &str, session: Option<&Session>) {
        let respawns = self.respawning.borrow_mut().remove(session_id);
        let Some(session) = session.filter(|session| is_command_terminal_session(*session)) else {
            return;
        };
        let slot = session.command_terminal_slot.clone().flatten();
        let Some(slot) = slot.filter(|slot| !slot.is_empty() && !session.project_id.is_empty())
        else {
            return;
        };
        let ended = EndedSlot {
            project_id: session.project_id.clone(),
            slot,
            session_id: session_id.to_owned(),
        };
        if respawns {
            self.await_respawn(ended);
        } else if !self.parts.starts.will_restore(session) {
            self.end_safely(&ended);
        }
    }

    /// `endCommandTerminalBrowserIfSlotEmpty`
    pub fn end_if_slot_empty(&self, project_id: &str, slot: &str, session_id: &str) {
        if self.parts.app.is_shutting_down() {
            return;
        }
        // The original also reports when this look fails, which it says is not known to happen. Here it cannot.
        let sessions = self.parts.sessions.list();
        if find_live_command_terminal_session(&sessions, project_id, slot).is_some() {
            return;
        }
        self.end_safely(&EndedSlot {
            project_id: project_id.to_owned(),
            slot: slot.to_owned(),
            session_id: session_id.to_owned(),
        });
    }

    fn await_respawn(self: &Rc<Self>, ended: EndedSlot) {
        let owner_key = ended.owner_key();
        if let Some(earlier) = self.checks.borrow_mut().remove(&owner_key) {
            self.parts.timers.clear(earlier);
        }
        let cleanup = Rc::downgrade(self);
        let check = move || {
            if let Some(cleanup) = cleanup.upgrade() {
                cleanup.check_respawn(ended);
            }
        };
        let timer = self.parts.timers.after(RESPAWN_SETTLE, check);
        self.checks.borrow_mut().insert(owner_key, timer);
    }

    fn check_respawn(self: &Rc<Self>, ended: EndedSlot) {
        self.checks.borrow_mut().remove(&ended.owner_key());
        if self
            .parts
            .starts
            .is_slot_starting(&ended.project_id, &ended.slot)
        {
            self.await_respawn(ended);
        } else {
            self.end_if_slot_empty(&ended.project_id, &ended.slot, &ended.session_id);
        }
    }

    /// `endCommandTerminalBrowserSafely`
    fn end_safely(&self, ended: &EndedSlot) {
        let slot = &ended.slot;
        if !self.parts.app.is_shutting_down() {
            let ending = self.parts.browsers.end_shell_pane(&ended.project_id, slot);
            let reports = self.parts.reports.clone();
            self.parts.background.spawn(Box::pin(async move {
                if let Err(error) = ending.await {
                    report(&*reports, "shell_end", &error);
                }
            }));
        }
        if let Err(error) = self.end(ended) {
            report(&*self.parts.reports, "browser_end", &error);
            tracing::warn!(
                "[browser-pane] Could not close the browser of Command Terminal {slot}: {error}"
            );
        }
    }

    /// `endCommandTerminalBrowser`
    fn end(&self, ended: &EndedSlot) -> Result<(), Failure> {
        let parts = &self.parts;
        let project_id = ended.project_id.as_str();
        let owner_key = ended.owner_key();
        if let Some(check) = self.checks.borrow_mut().remove(&owner_key) {
            parts.timers.clear(check);
        }
        let surfaces = parts.browsers.surfaces(&owner_key, project_id).into_iter();
        let panes: Vec<String> = surfaces
            .filter(|(_, kind)| *kind == BrowserSurfaceKind::Pane)
            .map(|(handle, _)| handle)
            .collect();
        if !panes.is_empty() {
            parts.browsers.mark_deliberate_close(&panes);
        }
        if !parts.window.is_destroyed() {
            parts
                .window
                .close_browser_panes(project_id, std::slice::from_ref(&owner_key))?;
        }
        if parts.pop_outs.has_browser(project_id, &owner_key) {
            parts.pop_outs.close_browser(project_id, &owner_key)?;
        }
        parts.browsers.destroy_lanes(&owner_key);
        // The slot's next terminal opens its pane as the user's page.
        parts.browsers.forget_agent_control(project_id, &owner_key);
        parts.browsers.forget_idle_close(&owner_key);
        parts.browsers.clear_reason(&owner_key);
        self.release_pages(&ended.session_id);
        let project_path = parts.repos.context(Some(project_id))?.project_path;
        if let Some(project_path) = project_path.filter(|path| !path.is_empty()) {
            parts.browsers.clear_address(&project_path, &owner_key)?;
            parts.browsers.clear_layout(&project_path, &ended.slot)?;
            self.discard_draft(&project_path, &owner_key, ended.slot.clone());
        }
        Ok(())
    }

    fn release_pages(&self, session_id: &str) {
        let releasing = self.parts.browsers.release_pages(session_id);
        let session_id = session_id.to_owned();
        self.parts.background.spawn(Box::pin(async move {
            if let Err(error) = releasing.await {
                tracing::warn!(
                    "[browser-release] Could not reset viewports or throttles for session {}: {error}",
                    kangentic_shared_domain::js::first_units(&session_id, 8)
                );
            }
        }));
    }

    fn discard_draft(&self, project_path: &str, owner_key: &str, slot: String) {
        let discarding = self.parts.browsers.discard_draft(project_path, owner_key);
        let reports = self.parts.reports.clone();
        self.parts.background.spawn(Box::pin(async move {
            if let Err(error) = discarding.await {
                report(&*reports, "annotation_draft_remove", &error);
                tracing::warn!(
                    "[command-terminal] Failed to remove annotation draft for {slot}: {error}"
                );
            }
        }));
    }
}

fn report(reports: &dyn Reports, step: &'static str, error: &Failure) {
    let tags = [("area", "command_terminal"), ("step", step)];
    reports.report(HANDLER_STEP, &**error, &tags, &[]);
}

impl fmt::Debug for SlotBrowsers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SlotBrowsers")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for CommandTerminalBrowserParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandTerminalBrowserParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for CommandTerminalBrowserCleanup {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandTerminalBrowserCleanup")
            .finish_non_exhaustive()
    }
}
