//! The panels of a task's window: Changes, Browser and Artifacts, what is chosen in each, and how wide they
//! are. They are saved with the task half a second after the last change.
//!
//! The same state serves windows that are no task: a Command Terminal, a dialog, a finished task. Those are
//! never saved.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::browser::{
    command_terminal_browser_owner, is_command_terminal_browser_owner,
};
use kangentic_shared_types::{
    ArtifactsPlace, BrowserCrashKind, BrowserOffscreenSurface, ChangesFileGroup, GitDiffScope,
    Number, OrUnknown, Task, TaskDetailViewState,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::state::{
    ArtifactsTypedText, ArtifactsVersion, BrowserNavigateRequest, CompletedViewRequest, EditedNote,
    PaneViewMode, SessionState,
};
use super::{Inner, Sessions};
use crate::flow::Running;
use crate::open::ArtifactNotesDraft;
use crate::window::parse_error;
use crate::{ById, Ids, Shared, put, take_out};

const SAVE_DELAY_MS: u32 = 500;

const DIALOG_IDS: [&str; 3] = [
    "new-task-dialog",
    "new-backlog-task-dialog",
    "board-manager-dialog",
];
/// What the id of a finished task's Changes tab starts with.
pub const COMPLETED_CHANGES_ENTITY_PREFIX: &str = "completed-";
const OTHER_WINDOW_PREFIXES: [&str; 3] = ["dialog-", "popout-", COMPLETED_CHANGES_ENTITY_PREFIX];

/// The id a Command Terminal's Changes pane keeps its state under.
#[must_use]
pub fn command_terminal_changes_entity_id(project_id: &str, slot: &str) -> String {
    command_terminal_browser_owner(project_id, slot)
}

/// Whether the id names a window that is no task, so its panels are not saved.
fn is_no_task(entity_id: &str) -> bool {
    DIALOG_IDS.contains(&entity_id)
        || is_command_terminal_browser_owner(entity_id)
        || OTHER_WINDOW_PREFIXES
            .iter()
            .any(|prefix| entity_id.starts_with(prefix))
}

struct PendingSave {
    state: TaskDetailViewState,
    project_id: Option<String>,
}

/// The saves that wait or run.
#[derive(Default)]
pub(super) struct PanelSaves {
    last_navigate_id: Cell<i64>,
    pending: RefCell<IndexMap<String, PendingSave>>,
    timers: RefCell<HashMap<String, u64>>,
    /// The newest save under way for each task.
    in_flight: RefCell<HashMap<String, u64>>,
    last_save: Cell<u64>,
    /// The project every save goes to, in a window that shows one task of a project that is not open.
    project_id: RefCell<Option<String>>,
}

/// Adds or removes an id. `ids` stays the same value when that changes nothing.
fn hold(ids: &mut Ids, id: &str, held: bool) {
    if ids.contains(id) != held {
        ids.change(|ids| {
            if held {
                ids.insert(id.to_owned());
            } else {
                ids.shift_remove(id);
            }
        });
    }
}

fn set_ids(ids: &mut Ids, next: Vec<String>) {
    let is_same = ids.len() == next.len() && next.iter().all(|id| ids.contains(id));
    if !is_same {
        *ids = Shared::new(next.into_iter().collect());
    }
}

/// What is saved of a task's window. Everything at its default is left out.
fn detail_view_state(state: &SessionState, task_id: &str) -> TaskDetailViewState {
    let is_open = |ids: &Ids| ids.contains(task_id).then_some(true);
    TaskDetailViewState {
        divider_ratio: state.divider_ratio.get(task_id).copied(),
        changes_open: is_open(&state.changes_open_tasks),
        browser_open: is_open(&state.browser_open_tasks),
        artifacts_open: is_open(&state.artifacts_open_tasks),
        artifacts_selected: state
            .artifacts_selected
            .get(task_id)
            .filter(|artifact_id| !artifact_id.is_empty())
            .cloned(),
        artifacts_place: state
            .artifacts_place
            .get(task_id)
            .map(|place| ArtifactsPlace::clone(place)),
        artifacts_notes: state.artifacts_notes.get(task_id).and_then(by_artifact),
        artifacts_typed: state.artifacts_typed.get(task_id).and_then(by_artifact),
        changes_selected_commit: state
            .changes_selected_commit
            .get(task_id)
            .cloned()
            .flatten()
            .filter(|commit| !commit.is_empty()),
        changes_history_height: state.changes_history_height.get(task_id).copied(),
        changes_view_mode: state.changes_view_mode.get(task_id).cloned(),
        changes_selected_file: state.changes_selected_file.get(task_id).cloned(),
        changes_selected_group: state
            .changes_selected_group
            .get(task_id)
            .map(|group| (*group).into()),
        changes_viewed_files: state
            .changes_viewed_files
            .get(task_id)
            .filter(|files| !files.is_empty())
            .map(|files| files.iter().cloned().collect()),
        changes_scope: state.changes_scope.get(task_id).cloned(),
        changes_file_tree_width: state.changes_file_tree_width.get(task_id).copied(),
    }
}

/// The entries of one task as JSON, or `None` when it has none.
fn by_artifact<T: Serialize>(entries: &ById<Shared<T>>) -> Option<IndexMap<String, Value>> {
    let written: IndexMap<String, Value> = entries
        .iter()
        .filter_map(|(artifact_id, entry)| {
            Some((artifact_id.clone(), serde_json::to_value(entry).ok()?))
        })
        .collect();
    (!written.is_empty()).then_some(written)
}

/// One field of the saved panels. A field that does not fit is left out, and the others still count.
fn read<T: DeserializeOwned>(saved: &Map<String, Value>, key: &str) -> Option<T> {
    serde_json::from_value(saved.get(key)?.clone()).ok()
}

fn is_true(saved: &Map<String, Value>, key: &str) -> bool {
    read(saved, key).unwrap_or(false)
}

/// A place saved by an old version for a page that was fitted to the pane says nothing, and is dropped.
fn read_artifacts_place(saved: &Map<String, Value>) -> Option<ArtifactsPlace> {
    let was_fitted = saved.get("artifactsPlace")?.get("fitted") == Some(&Value::Bool(true));
    let place: ArtifactsPlace = read(saved, "artifactsPlace")?;
    let is_known_fit = place.fit.as_ref().is_none_or(|fit| fit.known().is_some());
    (!was_fitted && is_known_fit).then_some(place)
}

fn read_typed_text(value: &Value) -> Option<ArtifactsTypedText> {
    let typed = value.as_object()?;
    let text = |key: &str| read(typed, key).unwrap_or_default();
    let typed = ArtifactsTypedText {
        message: text("message"),
        mark_text: text("markText"),
        editing: read::<EditedNote>(typed, "editing"),
    };
    (!typed.is_empty()).then_some(typed)
}

/// The restored entries of one task, by artifact.
fn read_by_artifact<T>(
    saved: &Map<String, Value>,
    key: &str,
    read_entry: impl Fn(&Value) -> Option<T>,
) -> Option<ById<Shared<T>>> {
    let restored: IndexMap<String, Shared<T>> = saved
        .get(key)?
        .as_object()?
        .iter()
        .filter_map(|(artifact_id, entry)| {
            Some((artifact_id.clone(), Shared::new(read_entry(entry)?)))
        })
        .collect();
    (!restored.is_empty()).then(|| Shared::new(restored))
}

/// Runs a macro over the state of a task's panels that is saved: first the lists of ids, then the maps.
macro_rules! saved_panels {
    ($apply:ident, $($rest:tt)*) => {
        $apply!(
            $($rest)*;
            changes_open_tasks, browser_open_tasks, artifacts_open_tasks;
            artifacts_selected, artifacts_place, artifacts_notes, artifacts_typed, changes_selected_commit,
            changes_history_height, changes_view_mode, changes_selected_file, changes_selected_group,
            changes_viewed_files, changes_scope, changes_file_tree_width, divider_ratio
        )
    };
}

impl SessionState {
    pub fn set_artifacts_picked(&mut self, task_id: &str, picked: Option<ArtifactsVersion>) {
        match picked {
            Some(picked) => put(&mut self.artifacts_picked, task_id, Shared::new(picked)),
            None => take_out(&mut self.artifacts_picked, task_id),
        }
    }

    pub fn set_artifacts_link(&mut self, task_id: &str, url: Option<&str>) {
        if self.artifacts_link.get(task_id).map(String::as_str) == url {
            return;
        }
        match url {
            Some(url) => put(&mut self.artifacts_link, task_id, url.to_owned()),
            None => take_out(&mut self.artifacts_link, task_id),
        }
    }

    pub fn set_artifacts_show_version(&mut self, task_id: &str, request: Option<ArtifactsVersion>) {
        match request {
            Some(request) => put(
                &mut self.artifacts_show_version,
                task_id,
                Shared::new(request),
            ),
            None => take_out(&mut self.artifacts_show_version, task_id),
        }
    }

    pub fn release_browser_hold(&mut self, task_id: &str) {
        hold(&mut self.browser_held_tasks, task_id, false);
    }

    pub fn set_browser_guest(&mut self, task_id: &str, web_contents_id: i64) {
        if self.browser_guest_tasks.get(task_id) != Some(&web_contents_id) {
            put(&mut self.browser_guest_tasks, task_id, web_contents_id);
        }
    }

    /// Forgets a pane's guest, unless another one took its place.
    pub fn clear_browser_guest(&mut self, task_id: &str, web_contents_id: i64) {
        if self.browser_guest_tasks.get(task_id) == Some(&web_contents_id) {
            take_out(&mut self.browser_guest_tasks, task_id);
        }
    }

    pub fn set_browser_crashed_tasks(&mut self, surfaces: IndexMap<String, BrowserCrashKind>) {
        if *self.browser_crashed_tasks != surfaces {
            self.browser_crashed_tasks = Shared::new(surfaces);
        }
    }

    pub fn set_browser_offscreen_tasks(&mut self, surfaces: Vec<BrowserOffscreenSurface>) {
        let driven = surfaces
            .iter()
            .filter(|surface| surface.driving)
            .map(|surface| surface.task_id.clone())
            .collect();
        set_ids(&mut self.browser_offscreen_driven_tasks, driven);
        let shown = surfaces
            .into_iter()
            .map(|surface| surface.task_id)
            .collect();
        set_ids(&mut self.browser_offscreen_tasks, shown);
    }

    pub fn refresh_browser_url(&mut self, task_id: &str) {
        self.browser_url_refresh_tokens
            .change(|tokens| *tokens.entry(task_id.to_owned()).or_default() += 1);
    }

    pub fn clear_browser_navigate(&mut self, owner_key: &str, request_id: i64) {
        if self
            .browser_navigate_requests
            .get(owner_key)
            .is_some_and(|request| request.id == request_id)
        {
            take_out(&mut self.browser_navigate_requests, owner_key);
        }
    }

    pub fn request_completed_view(&mut self, request: CompletedViewRequest) {
        self.completed_view_request = Some(Shared::new(request));
    }

    pub fn clear_completed_view_request(&mut self, task_id: &str) {
        if self
            .completed_view_request
            .as_ref()
            .is_some_and(|request| request.task_id == task_id)
        {
            self.completed_view_request = None;
        }
    }

    pub fn toggle_maximized(&mut self, task_id: &str) {
        let is_maximized = self.maximized_tasks.contains(task_id);
        hold(&mut self.maximized_tasks, task_id, !is_maximized);
    }

    /// Forgets the saved panels of a task, so that they can be read again.
    fn forget_detail_view(&mut self, task_id: &str) {
        macro_rules! forget {
            ($state:ident; $($ids:ident),+; $($record:ident),+) => {
                $(hold(&mut $state.$ids, task_id, false);)+
                $(take_out(&mut $state.$record, task_id);)+
            };
        }
        let state = self;
        hold(&mut state.hydrated_detail_view_tasks, task_id, false);
        take_out(&mut state.artifacts_link, task_id);
        saved_panels!(forget, state);
    }

    fn restore_detail_view(
        &mut self,
        task_id: &str,
        saved: &Map<String, Value>,
        read_notes: impl Fn(&Value) -> ArtifactNotesDraft,
    ) {
        fn restore<T: Clone>(record: &mut ById<T>, task_id: &str, value: Option<T>) {
            if let Some(value) = value {
                put(record, task_id, value);
            }
        }
        let has_text = |text: &String| !text.is_empty();

        restore(
            &mut self.divider_ratio,
            task_id,
            read(saved, "dividerRatio"),
        );
        for (ids, key) in [
            (&mut self.changes_open_tasks, "changesOpen"),
            (&mut self.browser_open_tasks, "browserOpen"),
            (&mut self.artifacts_open_tasks, "artifactsOpen"),
        ] {
            if is_true(saved, key) {
                hold(ids, task_id, true);
            }
        }
        restore(
            &mut self.artifacts_selected,
            task_id,
            read(saved, "artifactsSelected").filter(has_text),
        );
        restore(
            &mut self.artifacts_place,
            task_id,
            read_artifacts_place(saved).map(Shared::new),
        );
        restore(
            &mut self.artifacts_notes,
            task_id,
            read_by_artifact(saved, "artifactsNotes", |entry| {
                Some(read_notes(entry)).filter(|draft| !draft.is_empty())
            }),
        );
        restore(
            &mut self.artifacts_typed,
            task_id,
            read_by_artifact(saved, "artifactsTyped", read_typed_text),
        );
        restore(
            &mut self.changes_selected_commit,
            task_id,
            read(saved, "changesSelectedCommit"),
        );
        restore(
            &mut self.changes_history_height,
            task_id,
            read(saved, "changesHistoryHeight"),
        );
        restore(
            &mut self.changes_view_mode,
            task_id,
            read(saved, "changesViewMode"),
        );
        restore(
            &mut self.changes_selected_file,
            task_id,
            read(saved, "changesSelectedFile"),
        );
        restore(
            &mut self.changes_selected_group,
            task_id,
            read(saved, "changesSelectedGroup").filter(|group| *group == ChangesFileGroup::Staged),
        );
        restore(
            &mut self.changes_viewed_files,
            task_id,
            read::<IndexSet<String>>(saved, "changesViewedFiles")
                .filter(|files| !files.is_empty())
                .map(Shared::new),
        );
        restore(
            &mut self.changes_scope,
            task_id,
            read(saved, "changesScope"),
        );
        restore(
            &mut self.changes_file_tree_width,
            task_id,
            read(saved, "changesFileTreeWidth"),
        );
    }
}

/// How a Browser pane opens or closes.
#[derive(Debug, Clone, Default)]
pub struct BrowserOpenOptions {
    /// Keeps the page alive behind the closed pane.
    pub hold: bool,
    /// The project of the task, when it may not be the open one.
    pub project_id: Option<String>,
}

impl Sessions {
    /// Makes every save of this window go to one project. A window of its own calls it when it opens.
    pub fn set_detail_view_save_project(&self, project_id: &str) {
        self.0
            .panels
            .project_id
            .replace(Some(project_id.to_owned()));
    }

    /// Saves a task's panels now, when a save waits.
    pub fn flush_detail_view_save(&self, task_id: &str) -> Running<Result<(), CaughtError>> {
        let (sessions, task_id) = (self.clone(), task_id.to_owned());
        self.start(async move {
            let saves = &sessions.0.panels;
            sessions.clear_save_timer(&task_id);
            let Some(pending) = saves.pending.borrow_mut().shift_remove(&task_id) else {
                return Ok(());
            };
            let save = saves.last_save.get() + 1;
            saves.last_save.set(save);
            saves.in_flight.borrow_mut().insert(task_id.clone(), save);
            let answer = sessions.window().save_detail_view_state(
                &task_id,
                &pending.state,
                pending.project_id.as_deref(),
            );
            let saved = answer.await;
            let mut in_flight = saves.in_flight.borrow_mut();
            if in_flight.get(&task_id) == Some(&save) {
                in_flight.remove(&task_id);
            }
            saved
        })
    }

    /// Saves everything that waits, before the window closes.
    pub fn flush_all_detail_view_saves(&self) {
        let waiting: Vec<String> = self.0.panels.pending.borrow().keys().cloned().collect();
        for task_id in waiting {
            drop(self.flush_detail_view_save(&task_id));
        }
    }

    fn clear_save_timer(&self, task_id: &str) {
        let timer = self.0.panels.timers.borrow_mut().remove(task_id);
        if let Some(timer) = timer {
            self.window().clear_timer(timer);
        }
    }

    fn schedule_save(&self, task_id: &str, project_id: Option<&str>) {
        if is_no_task(task_id) {
            return;
        }
        let saves = &self.0.panels;
        let project_id = project_id
            .map(str::to_owned)
            .or_else(|| saves.project_id.borrow().clone())
            .or_else(|| self.window().current_project_id());
        // The window that shows the task saves it.
        if project_id
            .as_deref()
            .is_some_and(|project_id| self.window().is_task_popped_out(project_id, task_id))
        {
            return;
        }
        let state = detail_view_state(&self.get(), task_id);
        saves
            .pending
            .borrow_mut()
            .insert(task_id.to_owned(), PendingSave { state, project_id });
        self.clear_save_timer(task_id);
        let (sessions, owner): (Weak<Inner>, String) = (Rc::downgrade(&self.0), task_id.to_owned());
        let timer = self.window().set_timer(
            SAVE_DELAY_MS,
            Box::new(move || {
                if let Some(sessions) = sessions.upgrade() {
                    drop(Sessions(sessions).flush_detail_view_save(&owner));
                }
            }),
        );
        saves.timers.borrow_mut().insert(task_id.to_owned(), timer);
    }

    /// Changes the panels of a task, and saves them later.
    fn set_and_save(&self, task_id: &str, change: impl FnOnce(&mut SessionState)) {
        self.set(change);
        self.schedule_save(task_id, None);
    }

    pub fn toggle_changes_open(&self, task_id: &str) {
        let is_open = self.get().changes_open_tasks.contains(task_id);
        self.set_changes_open(task_id, !is_open, None);
    }

    pub fn set_changes_open(&self, task_id: &str, open: bool, project_id: Option<&str>) {
        if self.get().changes_open_tasks.contains(task_id) == open {
            return;
        }
        self.set(|state| {
            hold(&mut state.changes_open_tasks, task_id, open);
            state.changes_view_mode.change(|modes| {
                if open {
                    modes.insert(task_id.to_owned(), PaneViewMode::Split.into());
                } else {
                    modes.shift_remove(task_id);
                }
            });
        });
        self.schedule_save(task_id, project_id);
    }

    pub fn toggle_artifacts_open(&self, task_id: &str) {
        self.set_and_save(task_id, |state| {
            let is_open = state.artifacts_open_tasks.contains(task_id);
            hold(&mut state.artifacts_open_tasks, task_id, !is_open);
            state.set_artifacts_link(task_id, None);
        });
    }

    /// Opens the Artifacts pane at an artifact, in place of the other panes. It leaves an open one alone.
    pub fn open_artifacts(&self, task_id: &str, artifact_id: &str, project_id: &str) {
        if self.get().artifacts_open_tasks.contains(task_id) {
            return;
        }
        self.set(|state| {
            hold(&mut state.artifacts_open_tasks, task_id, true);
            put(
                &mut state.artifacts_selected,
                task_id,
                artifact_id.to_owned(),
            );
            if state.changes_open_tasks.contains(task_id) {
                hold(&mut state.changes_open_tasks, task_id, false);
                state.changes_view_mode.change(|modes| {
                    modes.shift_remove(task_id);
                });
            }
            if state.browser_open_tasks.contains(task_id) {
                hold(&mut state.browser_open_tasks, task_id, false);
                state.browser_held_tasks.change(|held| {
                    held.insert(task_id.to_owned());
                });
            }
            state.set_artifacts_link(task_id, None);
            state.set_shell_open(task_id, false);
        });
        // Before its saved panels are read there is nothing to save, and a save would lose them.
        if self.get().hydrated_detail_view_tasks.contains(task_id) {
            self.schedule_save(task_id, Some(project_id));
        }
    }

    /// Closes the Artifacts pane. It is saved only when a save is under way that would say it is open.
    pub fn close_artifacts(&self, task_id: &str, project_id: &str) {
        if !self.get().artifacts_open_tasks.contains(task_id) {
            return;
        }
        self.set(|state| {
            hold(&mut state.artifacts_open_tasks, task_id, false);
            state.set_artifacts_link(task_id, None);
        });
        let saves = &self.0.panels;
        let is_saving = saves.pending.borrow().contains_key(task_id)
            || saves.in_flight.borrow().contains_key(task_id);
        if is_saving {
            self.schedule_save(task_id, Some(project_id));
        }
    }

    pub fn set_artifacts_typed(
        &self,
        task_id: &str,
        artifact_id: &str,
        typed: ArtifactsTypedText,
        project_id: &str,
    ) {
        let entries = self
            .get()
            .artifacts_typed
            .get(task_id)
            .cloned()
            .unwrap_or_default();
        let previous = entries.get(artifact_id);
        if previous.map_or(typed.is_empty(), |previous| **previous == typed) {
            return;
        }
        self.set(|state| {
            put(
                &mut state.artifacts_typed,
                task_id,
                with_entry(
                    &entries,
                    artifact_id,
                    (!typed.is_empty()).then(|| typed.into()),
                ),
            );
        });
        self.schedule_save(task_id, Some(project_id));
    }

    pub fn set_artifacts_selected(&self, task_id: &str, artifact_id: Option<&str>) {
        self.set(|state| state.set_artifacts_link(task_id, None));
        if self
            .get()
            .artifacts_selected
            .get(task_id)
            .map(String::as_str)
            == artifact_id
        {
            return;
        }
        self.set_and_save(task_id, |state| match artifact_id {
            Some(artifact_id) if !artifact_id.is_empty() => {
                put(
                    &mut state.artifacts_selected,
                    task_id,
                    artifact_id.to_owned(),
                );
            }
            _ => state.artifacts_selected.change(|selected| {
                selected.shift_remove(task_id);
            }),
        });
    }

    pub fn set_artifacts_place(&self, task_id: &str, place: ArtifactsPlace) {
        if self
            .get()
            .artifacts_place
            .get(task_id)
            .is_some_and(|previous| **previous == place)
        {
            return;
        }
        self.set_and_save(task_id, |state| {
            put(&mut state.artifacts_place, task_id, Shared::new(place));
        });
    }

    /// Keeps the notes a person has not sent. An artifact with none has [`ArtifactNotesDraft::empty`].
    pub fn set_artifact_notes(
        &self,
        task_id: &str,
        artifact_id: &str,
        draft: Shared<ArtifactNotesDraft>,
    ) {
        let entries = self
            .get()
            .artifacts_notes
            .get(task_id)
            .cloned()
            .unwrap_or_default();
        if entries
            .get(artifact_id)
            .cloned()
            .unwrap_or_else(ArtifactNotesDraft::empty)
            == draft
        {
            return;
        }
        self.set_and_save(task_id, |state| {
            put(
                &mut state.artifacts_notes,
                task_id,
                with_entry(&entries, artifact_id, (!draft.is_empty()).then_some(draft)),
            );
        });
    }

    pub fn toggle_browser_open(&self, task_id: &str) {
        let is_open = self.get().browser_open_tasks.contains(task_id);
        self.set_browser_open(
            task_id,
            !is_open,
            &BrowserOpenOptions {
                hold: true,
                project_id: None,
            },
        );
    }

    pub fn set_browser_open(&self, task_id: &str, open: bool, options: &BrowserOpenOptions) {
        let changes = self.get().browser_open_tasks.contains(task_id) != open;
        self.set(|state| {
            hold(&mut state.browser_open_tasks, task_id, open);
            hold(
                &mut state.browser_held_tasks,
                task_id,
                !open && options.hold,
            );
        });
        if changes {
            self.schedule_save(task_id, options.project_id.as_deref());
        }
    }

    /// Asks the main process which Browser panes crashed. No answer leaves the state alone.
    pub fn load_browser_crashed_tasks(&self) -> Running<()> {
        let sessions = self.clone();
        self.start(async move {
            if let Ok(surfaces) = sessions.window().crashed_surfaces().await {
                sessions.set(|state| state.set_browser_crashed_tasks(surfaces));
            }
        })
    }

    /// Asks the main process which Browser panes run with no window. No answer leaves the state alone.
    pub fn load_browser_offscreen_tasks(&self) -> Running<()> {
        let sessions = self.clone();
        self.start(async move {
            if let Ok(surfaces) = sessions.window().offscreen_surfaces().await {
                sessions.set(|state| state.set_browser_offscreen_tasks(surfaces));
            }
        })
    }

    /// Asks a Browser pane to open an address.
    pub fn request_browser_navigate(&self, owner_key: &str, url: &str) {
        let last_id = &self.0.panels.last_navigate_id;
        let id = self.window().now().max(last_id.get() + 1);
        last_id.set(id);
        self.set(|state| {
            let request = BrowserNavigateRequest {
                url: url.to_owned(),
                id,
            };
            put(
                &mut state.browser_navigate_requests,
                owner_key,
                Shared::new(request),
            );
        });
    }

    pub fn set_changes_selected_commit(&self, task_id: &str, commit_oid: Option<&str>) {
        self.set_and_save(task_id, |state| {
            put(
                &mut state.changes_selected_commit,
                task_id,
                commit_oid.map(str::to_owned),
            );
        });
    }

    /// `None` goes back to the height the pane starts with.
    pub fn set_changes_history_height(&self, task_id: &str, height: Option<Number>) {
        self.set_and_save(task_id, |state| {
            set_or_forget(&mut state.changes_history_height, task_id, height);
        });
    }

    /// `None` goes back to the width the file list starts with.
    pub fn set_changes_file_tree_width(&self, task_id: &str, width: Option<Number>) {
        self.set_and_save(task_id, |state| {
            set_or_forget(&mut state.changes_file_tree_width, task_id, width);
        });
    }

    pub fn set_changes_view_mode(&self, task_id: &str, mode: PaneViewMode) {
        self.set_and_save(task_id, |state| {
            put(&mut state.changes_view_mode, task_id, mode.into());
        });
    }

    pub fn set_divider_ratio(&self, task_id: &str, ratio: Number) {
        self.set_and_save(task_id, |state| {
            put(&mut state.divider_ratio, task_id, ratio)
        });
    }

    pub fn set_changes_scope(&self, task_id: &str, scope: GitDiffScope) {
        self.set_and_save(task_id, |state| {
            put(&mut state.changes_scope, task_id, OrUnknown::Known(scope));
        });
    }

    pub fn toggle_changes_file_viewed(&self, task_id: &str, file_path: &str) {
        self.set_and_save(task_id, |state| {
            let mut files = state
                .changes_viewed_files
                .get(task_id)
                .cloned()
                .unwrap_or_default();
            let is_viewed = files.contains(file_path);
            hold(&mut files, file_path, !is_viewed);
            put(&mut state.changes_viewed_files, task_id, files);
        });
    }

    pub fn mark_changes_file_viewed(&self, task_id: &str, file_path: &str) {
        let mut files = self
            .get()
            .changes_viewed_files
            .get(task_id)
            .cloned()
            .unwrap_or_default();
        if files.contains(file_path) {
            return;
        }
        hold(&mut files, file_path, true);
        self.set_and_save(task_id, |state| {
            put(&mut state.changes_viewed_files, task_id, files);
        });
    }

    /// Chooses a file in the Changes pane. `group` matters only when it is `Staged`.
    pub fn set_changes_selected_file(
        &self,
        task_id: &str,
        file_path: Option<&str>,
        group: Option<ChangesFileGroup>,
    ) {
        let state = self.get();
        let current = state.changes_selected_file.get(task_id).map(String::as_str);
        let current_group = state.changes_selected_group.get(task_id).copied();
        let group = group.filter(|group| file_path.is_some() && *group == ChangesFileGroup::Staged);
        if current == file_path && current_group == group {
            return;
        }
        self.set_and_save(task_id, |state| {
            state.changes_selected_group.change(|groups| {
                groups.shift_remove(task_id);
                if let Some(group) = group {
                    groups.insert(task_id.to_owned(), group);
                }
            });
            set_or_forget(
                &mut state.changes_selected_file,
                task_id,
                file_path.map(str::to_owned),
            );
        });
    }

    /// Reads a task's saved panels again, after another window changed them. A save that waits here is old.
    pub fn reload_detail_view_state(&self, task_id: &str, task: Option<&Shared<Task>>) {
        self.clear_save_timer(task_id);
        self.0.panels.pending.borrow_mut().shift_remove(task_id);
        self.set(|state| state.forget_detail_view(task_id));
        if let Some(task) = task {
            self.hydrate_detail_view_state_for_tasks(std::slice::from_ref(task));
        }
    }

    /// Reads the saved panels of the tasks this window has not read yet.
    pub fn hydrate_detail_view_state_for_tasks(&self, tasks: &[Shared<Task>]) {
        let state = self.get();
        let unseen: Vec<&Shared<Task>> = tasks
            .iter()
            .filter(|task| !state.hydrated_detail_view_tasks.contains(&task.id))
            .collect();
        if unseen.is_empty() {
            return;
        }
        let saved: Vec<(&str, &str)> = unseen
            .iter()
            .filter_map(|task| Some((task.id.as_str(), task.detail_view_state.as_deref()?)))
            .filter(|(_, text)| !text.is_empty())
            .collect();
        let mut readable = Vec::new();
        for (task_id, text) in &saved {
            match serde_json::from_str::<Value>(text) {
                Ok(Value::Object(fields)) => readable.push((*task_id, fields)),
                Ok(_) => {}
                Err(error) => {
                    self.window().report_failure(
                        "task_detail",
                        "view_state_parse",
                        &parse_error(&error),
                    );
                }
            }
        }
        self.set(|state| {
            state
                .hydrated_detail_view_tasks
                .change(|hydrated| hydrated.extend(unseen.iter().map(|task| task.id.clone())));
            if saved.is_empty() {
                return;
            }
            // The original replaces every one of these at once, whichever of them a task has saved.
            macro_rules! renew {
                ($state:ident; $($ids:ident),+; $($record:ident),+) => {
                    $($state.$ids.change(|_| ());)+
                    $($state.$record.change(|_| ());)+
                };
            }
            saved_panels!(renew, state);
            for (task_id, fields) in &readable {
                state.restore_detail_view(task_id, fields, |entry| {
                    self.window().read_notes_draft(entry)
                });
            }
        });
    }
}

fn set_or_forget<T: Clone>(record: &mut ById<T>, task_id: &str, value: Option<T>) {
    record.change(|record| match value {
        Some(value) => {
            record.insert(task_id.to_owned(), value);
        }
        None => {
            record.shift_remove(task_id);
        }
    });
}

/// The entries with this one last, or without it.
fn with_entry<T>(entries: &ById<Shared<T>>, id: &str, entry: Option<Shared<T>>) -> ById<Shared<T>> {
    entries.with(|entries| {
        entries.shift_remove(id);
        if let Some(entry) = entry {
            entries.insert(id.to_owned(), entry);
        }
    })
}
