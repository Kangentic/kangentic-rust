//! What the pages of the browser ask of the app and tell it. They do so from any thread, and the app's own state is on
//! one.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use kangentic_browser_sessions::lanes::lane_handoff::{HandoffHost, install_lane_handoff};
use kangentic_browser_sessions::pane::pane_opener::{
    BrowserOverrides, CurrentProject, OpenerHost, ServedBuild,
};
use kangentic_shared_domain::browser::{
    parse_command_terminal_browser_owner, parse_design_agent_browser_owner,
};
use kangentic_shared_types::{BrowserPaneOpenPurpose, ipc};
use serde_json::{Value, json};

use super::{AppBrowser, BrowserMessages};
use crate::app::{Background, Failure};
use crate::main_thread::MainThread;

/// The app, as `browser-pane-opener.ts` and `browser-lane-handoff.ts` ask it.
pub(crate) struct Host(pub(crate) MainThread<BrowserMessages>);

impl OpenerHost for Host {
    fn current_project(&self) -> CurrentProject {
        self.0
            .ask(CurrentProject::default(), |app| app.current_project())
    }

    fn project_path(&self, project_id: &str) -> Option<PathBuf> {
        let project_id = project_id.to_owned();
        let asked = move |app: &Rc<BrowserMessages>| app.path_of(&project_id);
        self.0.ask(None, asked).map(PathBuf::from)
    }

    fn folder_exists(&self, folder: &Path) -> bool {
        folder.exists()
    }

    fn browser_overrides(&self, project: &Path) -> Option<BrowserOverrides> {
        let project = project.to_string_lossy().into_owned();
        self.0
            .ask(None, move |app| app.parts.settings.of_project(&project))
    }

    fn task_exists(&self, project_id: &str, task_id: &str) -> bool {
        let (project_id, task_id) = (project_id.to_owned(), task_id.to_owned());
        self.0
            .ask(false, move |app| app.task_exists(&project_id, &task_id))
    }

    fn command_terminal_live(&self, project_id: &str, slot: &str) -> bool {
        let (project_id, slot) = (project_id.to_owned(), slot.to_owned());
        self.0
            .ask(false, move |app| app.is_slot_live(&project_id, &slot))
    }

    fn served_build(&self, task_id: &str) -> Option<ServedBuild> {
        let task_id = task_id.to_owned();
        self.0
            .ask(None, move |app| app.parts.builds.of_task(&task_id))
    }

    fn detail_is_open(&self, project_id: &str, task_id: &str) -> bool {
        let (project_id, task_id) = (project_id.to_owned(), task_id.to_owned());
        self.0
            .ask(false, move |app| app.detail_is_open(&project_id, &task_id))
    }

    fn request_open(&self, project_id: &str, owner: &str, purpose: BrowserPaneOpenPurpose) -> bool {
        let values = vec![json!(project_id), json!(owner), json!(purpose)];
        self.0.ask(false, move |app| {
            app.request(ipc::BROWSER_PANE_OPEN_REQUEST, &values)
        })
    }

    fn request_close(&self, project_id: &str, owners: &[String]) -> bool {
        let values = vec![json!(project_id), json!(owners)];
        self.0.ask(false, move |app| {
            app.request(ipc::BROWSER_PANE_CLOSE_REQUEST, &values)
        })
    }
}

impl HandoffHost for Host {
    fn has_live_session(&self, owner: &str) -> bool {
        let owner = owner.to_owned();
        self.0.ask(false, move |app| app.has_live_session(&owner))
    }

    fn is_shutting_down(&self) -> bool {
        self.0.ask(true, |app| app.parts.app.is_shutting_down())
    }
}

impl BrowserMessages {
    /// What `registerBrowserHandlers` connects beside its messages. Call it once, on the app's own thread.
    pub fn connect(self: &Rc<Self>, browser: &AppBrowser, background: &dyn Background) {
        let main = MainThread::of(self, background);
        browser.opener.set_host(Some(Arc::new(Host(main.clone()))));
        install_lane_handoff(
            &browser.registry,
            &browser.lanes,
            &browser.guests,
            Arc::new(Host(main.clone())),
        );
        let told = main.clone();
        let changed = move || told.tell(|app| app.lanes_changed());
        browser.lanes.set_change_listener(Some(Arc::new(changed)));
        let told = main.clone();
        let closed_itself = move |owner: &str| {
            let owner = owner.to_owned();
            told.tell(move |app| app.lane_closed_itself(&owner));
        };
        browser
            .lanes
            .set_closed_itself_listener(Some(Arc::new(closed_itself)));
        let told = main.clone();
        let stopped = move || told.tell(|app| app.push_crashed_surfaces());
        browser.crashes.set_listener(Some(Arc::new(stopped)));
        // A page can stop before its pane registers, and go to another owner after.
        let listening = browser
            .registry
            .on_membership_change(move || main.tell(|app| app.push_crashed_surfaces()));
        *self.listening.borrow_mut() = Some(listening);
    }

    pub(crate) fn current_project(&self) -> CurrentProject {
        let open = &self.parts.repos.open;
        CurrentProject {
            id: open.id(),
            path: open.path().map(PathBuf::from),
        }
    }

    /// Any project's folder. The original lets a list of projects that cannot be read end the agent's call. Here
    /// the call goes on without a folder, and the failure is reported.
    fn path_of(&self, project_id: &str) -> Option<String> {
        self.project_path(Some(project_id)).unwrap_or_else(|error| {
            self.report(&error, "project_path_read");
            None
        })
    }

    pub(crate) fn task_exists(&self, project_id: &str, task_id: &str) -> bool {
        let read = || -> Result<bool, Failure> {
            let repos = self.parts.repos.of(Some(project_id))?;
            Ok(repos.tasks().get_by_id(task_id)?.is_some())
        };
        read().unwrap_or_else(|error| {
            self.report(&error, "task_exists_read");
            false
        })
    }

    pub(crate) fn detail_is_open(&self, project_id: &str, task_id: &str) -> bool {
        self.parts.details.owner_of(project_id, task_id).is_some()
    }

    /// `send`: whether there is a window to tell. A Command Terminal's window shows panes too.
    pub(crate) fn request(&self, channel: &str, values: &[Value]) -> bool {
        let has_window = !self.parts.window.is_destroyed();
        if has_window {
            self.parts.windows.broadcast(channel, values);
        }
        has_window
    }

    /// Whether an agent runs, or waits to, that a page is kept for.
    pub(crate) fn has_live_session(&self, owner: &str) -> bool {
        match parse_command_terminal_browser_owner(owner) {
            Some(terminal) => self.is_slot_live(terminal.project_id, terminal.slot),
            None => self.parts.sessions.has_live_session_for_task(owner),
        }
    }

    /// Tells the windows which tasks have a hidden page. The cards show it, and the user can close it there.
    pub(crate) fn lanes_changed(&self) {
        let surfaces = json!(self.offscreen_surfaces());
        self.parts
            .windows
            .broadcast(ipc::BROWSER_OFFSCREEN_SURFACES, &[surfaces]);
    }

    /// The page of a Design agent that closed itself does not open again there: a form could be sent twice.
    pub(crate) fn lane_closed_itself(&self, owner: &str) {
        if let Some(task_id) = parse_design_agent_browser_owner(owner) {
            self.parts.surfaces.forget_design_browser(task_id);
        }
    }

    /// `pushCrashedSurfaces`: tells the windows whose pages stopped, when that changed.
    pub(crate) fn push_crashed_surfaces(&self) {
        let surfaces = self.crashed_surfaces();
        let sorted = surfaces.clone().into_iter().collect();
        if self.last_crashed.replace(sorted) != *self.last_crashed.borrow() {
            self.parts
                .windows
                .broadcast(ipc::BROWSER_CRASHED_SURFACES, &[json!(surfaces)]);
        }
    }
}
