//! `pop-out.ts`: opens, finds and closes the windows of their own that a surface can have.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_pop_out::{OpenOptions, PopOutWindowManager, Rect};
use kangentic_shared_domain::sessions::{is_command_terminal_session, is_live_session_status};
use kangentic_shared_types::{PopOutAdoption, PopOutDescriptor, PopOutKind, Session};
use serde_json::Value;

use crate::app::{Failure, MainWindow, OpenProject, PageEvent, Sessions};

/// `popOutWindowManager`
pub trait PopOutWindows {
    /// `open`: whether there is a window for it now. `false` when the kind has as many as it may have.
    ///
    /// # Errors
    /// When the window cannot be made.
    fn open(
        &self,
        descriptor: PopOutDescriptor,
        seed: Option<Value>,
        opener: Rect,
    ) -> Result<bool, Failure>;

    fn close(&self, descriptor: &PopOutDescriptor);

    /// `focus`: whether that window is open. `terminal` is the Command Terminal it shows then.
    fn focus(&self, descriptor: &PopOutDescriptor, terminal: Option<&Session>) -> bool;

    fn has(&self, descriptor: &PopOutDescriptor) -> bool;

    fn list_open_keys(&self) -> Vec<String>;

    fn await_adoption(&self, page_id: u32) -> LocalBoxFuture<'static, Option<PopOutAdoption>>;

    fn set_prewarm_demand(&self, page_id: u32, kind: PopOutKind, wanted: bool);

    /// `clearPrewarmDemand`. Nothing happens for a page that asked for nothing.
    fn clear_prewarm_demand(&self, page_id: u32);
}

impl PopOutWindows for Rc<PopOutWindowManager> {
    fn open(
        &self,
        descriptor: PopOutDescriptor,
        seed: Option<Value>,
        opener: Rect,
    ) -> Result<bool, Failure> {
        let options = OpenOptions {
            seed,
            opener: Some(opener),
            ..OpenOptions::default()
        };
        Ok(PopOutWindowManager::open(self, descriptor, options)?.is_some())
    }

    fn close(&self, descriptor: &PopOutDescriptor) {
        PopOutWindowManager::close(self, descriptor);
    }

    fn focus(&self, descriptor: &PopOutDescriptor, terminal: Option<&Session>) -> bool {
        PopOutWindowManager::focus(self, descriptor, terminal)
    }

    fn has(&self, descriptor: &PopOutDescriptor) -> bool {
        PopOutWindowManager::has(self, descriptor)
    }

    fn list_open_keys(&self) -> Vec<String> {
        PopOutWindowManager::list_open_keys(self)
    }

    fn await_adoption(&self, page_id: u32) -> LocalBoxFuture<'static, Option<PopOutAdoption>> {
        Box::pin(PopOutWindowManager::await_adoption(self, page_id))
    }

    fn set_prewarm_demand(&self, page_id: u32, kind: PopOutKind, wanted: bool) {
        PopOutWindowManager::set_prewarm_demand(self, page_id, kind, wanted);
    }

    fn clear_prewarm_demand(&self, page_id: u32) {
        PopOutWindowManager::clear_prewarm_demand(self, page_id);
    }
}

/// Where a window is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OpenerWindow {
    At(Rect),
    Destroyed,
}

/// The desktop.
pub trait Desk {
    /// `BrowserWindow.fromWebContents(page)`. `None` when no window has the page.
    fn window_of(&self, page_id: u32) -> Option<OpenerWindow>;

    /// `screen.getPrimaryDisplay().bounds`
    fn primary_display(&self) -> Rect;
}

/// `registerPopOutHandlers`
#[derive(Clone)]
pub struct PopOutMessages {
    pub windows: Rc<dyn PopOutWindows>,
    pub desk: Rc<dyn Desk>,
    pub main_window: Rc<dyn MainWindow>,
    pub open: Rc<dyn OpenProject>,
    pub sessions: Rc<dyn Sessions>,
}

impl PopOutMessages {
    /// `IPC.POPOUT_OPEN`: whether the window is there. The new window goes on the display that the window of
    /// the click is not on, and that one can be a pop-out itself.
    ///
    /// # Errors
    /// When the window cannot be made.
    pub fn open(
        &self,
        page_id: u32,
        descriptor: PopOutDescriptor,
        seed: Option<Value>,
    ) -> Result<bool, Failure> {
        let main_window = || self.desk.window_of(self.main_window.page_id());
        let bounds = match self.desk.window_of(page_id).or_else(main_window) {
            Some(OpenerWindow::At(bounds)) => bounds,
            Some(OpenerWindow::Destroyed) | None => self.desk.primary_display(),
        };
        self.windows.open(descriptor, seed, bounds)
    }

    /// `IPC.POPOUT_CLOSE`
    pub fn close(&self, descriptor: &PopOutDescriptor) {
        self.windows.close(descriptor);
    }

    /// `IPC.POPOUT_FOCUS`. One Command Terminal of the open project comes forward only for the main window, and
    /// only while it runs.
    #[must_use]
    pub fn focus(&self, page_id: u32, descriptor: &PopOutDescriptor) -> bool {
        let PopOutDescriptor::CommandTerminal(params) = descriptor else {
            return self.windows.focus(descriptor, None);
        };
        let session_id = params
            .focus_session_id
            .as_deref()
            .filter(|id| !id.is_empty());
        let Some(session_id) = session_id else {
            return self.windows.focus(descriptor, None);
        };
        if self.main_window.page_id() != page_id
            || self.open.id().as_ref() != Some(&params.project_id)
        {
            return false;
        }
        let session = self.sessions.get(session_id).filter(|session| {
            let slot = session
                .command_terminal_slot
                .as_ref()
                .and_then(Option::as_deref);
            session.project_id == params.project_id
                && slot.is_some_and(|slot| !slot.is_empty())
                && is_command_terminal_session(session)
                && is_live_session_status(session.status)
        });
        session.is_some_and(|session| self.windows.focus(descriptor, Some(&session)))
    }

    /// `IPC.POPOUT_IS_OPEN`
    #[must_use]
    pub fn is_open(&self, descriptor: &PopOutDescriptor) -> bool {
        self.windows.has(descriptor)
    }

    /// `IPC.POPOUT_LIST_OPEN`
    #[must_use]
    pub fn list_open(&self) -> Vec<String> {
        self.windows.list_open_keys()
    }

    /// `IPC.POPOUT_ADOPT`. For a window that was made ahead it answers once an open takes the window.
    pub fn adopt(&self, page_id: u32) -> LocalBoxFuture<'static, Option<PopOutAdoption>> {
        self.windows.await_adoption(page_id)
    }

    /// `IPC.POPOUT_PREWARM`
    pub fn prewarm(&self, page_id: u32, kind: PopOutKind, wanted: bool) {
        self.windows.set_prewarm_demand(page_id, kind, wanted);
    }

    /// `watchPrewarmSender`: the app calls this for every page. A page that reloads or dies takes nothing back
    /// itself. A new document counts once it is there, because the old page can still ask until then.
    pub fn page_event(&self, page_id: u32, event: PageEvent) {
        match event {
            PageEvent::Navigated | PageEvent::RendererGone | PageEvent::Destroyed => {
                self.windows.clear_prewarm_demand(page_id);
            }
            PageEvent::StartedNavigation { .. } => {}
        }
    }
}

impl fmt::Debug for PopOutMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PopOutMessages")
            .finish_non_exhaustive()
    }
}
