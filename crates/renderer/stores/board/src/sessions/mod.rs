//! The sessions a window knows of, the panels of each task's window, the Command Terminal and the Shell pane.
//!
//! [`SessionState`] is the state, with the changes that touch nothing else as its own functions. An action
//! that also calls the main process, saves, or starts a timer is a function of [`Sessions`].

mod design_agent;
mod session_index;
mod shell_pane;
mod state;
mod task_panels;
mod transient;
mod transient_recovery;

use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_shared_types::{
    BrowserCrashKind, BrowserOffscreenSurface, GitWorktreeHeadResult, Session,
    SessionInjectSettingsInput, SessionInjectSettingsResult, ShellPaneOwner,
    SpawnTransientSessionInput, SpawnTransientSessionResult, TaskDetailViewState,
};
use serde_json::Value;

pub use design_agent::*;
pub use session_index::*;
pub use shell_pane::*;
pub use state::*;
pub use task_panels::*;
pub use transient::*;
pub use transient_recovery::*;

use crate::Shared;
use crate::flow::{Running, start};
use crate::open::ArtifactNotesDraft;
use crate::store::Store;
use crate::window::{Answer, Window};

/// What the session actions need besides [`Window`]. The calls to the main process have the name of their
/// function in `window.electronAPI`.
pub trait SessionWindow: Window {
    /// `sessions.spawnTransient`
    fn spawn_transient(
        &self,
        input: SpawnTransientSessionInput,
    ) -> Answer<SpawnTransientSessionResult>;
    /// `sessions.killTransient`. `respawn` says that another session takes the slot at once.
    fn kill_transient(&self, session_id: &str, respawn: bool) -> Answer<()>;
    /// `sessions.setTransientBranch`
    fn set_transient_branch(&self, session_id: &str, branch: &str) -> Answer<()>;
    /// `sessions.injectSettings`
    fn inject_settings(
        &self,
        input: SessionInjectSettingsInput,
    ) -> Answer<SessionInjectSettingsResult>;
    /// `sessions.startShell`
    fn start_shell(&self, project_id: &str, owner: &ShellPaneOwner) -> Answer<Session>;
    /// `git.worktreeHead`
    fn worktree_head(&self, path: &str) -> Answer<GitWorktreeHeadResult>;
    /// `tasks.setDetailViewState`
    fn save_detail_view_state(
        &self,
        task_id: &str,
        state: &TaskDetailViewState,
        project_id: Option<&str>,
    ) -> Answer<()>;
    /// `browser.getCrashedSurfaces`
    fn crashed_surfaces(&self) -> Answer<IndexMap<String, BrowserCrashKind>>;
    /// `browser.getOffscreenSurfaces`
    fn offscreen_surfaces(&self) -> Answer<Vec<BrowserOffscreenSurface>>;

    /// `upsertSession` of the session store: [`upsert_session`], and the end of the task's spawn progress.
    fn upsert_session(&self, session: &Shared<Session>);
    /// `claimArrivalFocus`: the terminal of this session may take the focus when it arrives.
    fn claim_arrival_focus(&self, session_id: &str);
    /// `isTaskPoppedOut`: whether a window of its own shows the task, and saves its panels.
    fn is_task_popped_out(&self, project_id: &str, task_id: &str) -> bool;
    /// `readNotesDraft`: the notes a task's saved panels hold for one artifact.
    fn read_notes_draft(&self, saved: &Value) -> ArtifactNotesDraft;

    /// Runs `ring` after `delay_ms`, once, and gives back what [`Self::clear_timer`] takes.
    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64;
    fn clear_timer(&self, timer: u64);
}

struct Inner {
    store: Store<SessionState>,
    window: Rc<dyn SessionWindow>,
    head_refreshes: transient::HeadRefreshes,
    panels: task_panels::PanelSaves,
}

/// The session state of a window, and what can be done with it. A clone is the same one.
#[derive(Clone)]
pub struct Sessions(Rc<Inner>);

impl Sessions {
    #[must_use]
    pub fn new(store: Store<SessionState>, window: Rc<dyn SessionWindow>) -> Self {
        Self(Rc::new(Inner {
            store,
            window,
            head_refreshes: transient::HeadRefreshes::default(),
            panels: task_panels::PanelSaves::default(),
        }))
    }

    #[must_use]
    pub fn store(&self) -> &Store<SessionState> {
        &self.0.store
    }

    /// The state as it is now.
    #[must_use]
    pub fn get(&self) -> Rc<SessionState> {
        self.0.store.get()
    }

    /// Changes the state, and gives back what changed.
    pub fn set(&self, change: impl FnOnce(&mut SessionState)) -> Vec<SessionField> {
        self.0.store.set(change)
    }

    fn window(&self) -> &dyn SessionWindow {
        &*self.0.window
    }

    fn start<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        start(|rest| self.window().spawn(rest), work)
    }
}
