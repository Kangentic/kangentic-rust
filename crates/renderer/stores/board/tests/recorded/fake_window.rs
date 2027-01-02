//! The window a scenario runs in. It writes down every call, and answers when the scenario says so.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, poll_fn};
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_error_reporting::ipc_rejection::is_ipc_rejection_main_saw;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{
    BoardStopFacts, WorkflowMoveCheck, WorkflowMoveOrigin, is_stopped_on_board,
    workflow_move_refusal,
};
use kangentic_shared_types::*;
use kangentic_ui_stores_board::board::BoardWindow;
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::sessions::{SessionWindow, upsert_session};
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::{SessionState, Shared, Store, Subscription};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::play::project;
use super::rows::{grow, shrink};

type Settled = Rc<RefCell<Option<Result<Value, String>>>>;

struct Timer {
    due: i64,
    ring: Box<dyn FnOnce()>,
}

type ProgressListener = Box<dyn Fn(TaskBulkDeleteProgress)>;

pub struct FakeWindow {
    pub log: Rc<RefCell<Vec<Value>>>,
    /// The projects whose kept state was called out of date.
    pub stale: RefCell<Vec<String>>,
    pub claim: RefCell<Option<String>>,
    pub project: RefCell<Option<OpenProject>>,
    pub sessions: Store<SessionState>,
    popped_out: Option<(String, String)>,
    is_first_run_over: bool,
    /// The board each project was last left on.
    open_boards: RefCell<BTreeMap<String, String>>,
    /// The state of the workflow `w1`.
    workflow: Option<OrUnknown<WorkflowState>>,
    has_pending_icons: bool,
    /// The project that opens at the moment the icons are asked for.
    opens_at_icons: Option<OpenProject>,
    bulk_progress: RefCell<Option<ProgressListener>>,
    replies: Value,
    waiting: RefCell<Vec<(String, Settled)>>,
    work: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    timers: RefCell<BTreeMap<u64, Timer>>,
    next_timer: Cell<u64>,
    now: Cell<i64>,
}

impl FakeWindow {
    pub fn new(sessions: Store<SessionState>, scenario: &Value) -> Self {
        Self {
            log: Rc::default(),
            stale: RefCell::default(),
            claim: RefCell::default(),
            project: RefCell::default(),
            sessions,
            popped_out: serde_json::from_value(scenario["poppedOut"].clone()).ok(),
            is_first_run_over: scenario["firstRunDone"] != false,
            open_boards: serde_json::from_value(scenario["savedBoards"].clone())
                .unwrap_or_default(),
            workflow: serde_json::from_value(scenario["workflow"].clone()).unwrap(),
            has_pending_icons: scenario["pendingIcons"] == true,
            opens_at_icons: project(&scenario["opensAtIcons"]),
            bulk_progress: RefCell::default(),
            replies: scenario["replies"].clone(),
            waiting: RefCell::default(),
            work: RefCell::default(),
            timers: RefCell::default(),
            next_timer: Cell::new(1),
            // 2026-05-01T08:00:00.000Z, the time every scenario starts at.
            now: Cell::new(1_777_622_400_000),
        }
    }

    pub fn note(&self, entry: Value) {
        self.log.borrow_mut().push(shrink(entry));
    }

    pub fn call<T: DeserializeOwned + 'static>(
        &self,
        name: &str,
        arguments: Vec<Value>,
    ) -> Answer<T> {
        let mut entry = vec![json!("call"), json!(name)];
        entry.extend(
            arguments
                .into_iter()
                .map(|argument| sorted(shrink(argument))),
        );
        self.log.borrow_mut().push(entry.into());
        let settled = Settled::default();
        if let Some(reply) = self.replies.get(name) {
            settled.replace(Some(Ok(reply.clone())));
        } else {
            self.waiting
                .borrow_mut()
                .push((name.to_owned(), Rc::clone(&settled)));
        }
        let name = name.to_owned();
        let mut asked = false;
        Box::pin(poll_fn(move |_| {
            // A promise that is settled already is still not read before the code after the call.
            if !std::mem::replace(&mut asked, true) {
                return Poll::Pending;
            }
            match settled.borrow_mut().take() {
                None => Poll::Pending,
                Some(Ok(value)) => Poll::Ready(Ok(serde_json::from_value(grow(value))
                    .unwrap_or_else(|error| panic!("the answer to {name}: {error}")))),
                Some(Err(message)) => Poll::Ready(Err(CaughtError {
                    name: Some("Error".to_owned()),
                    message,
                    ..CaughtError::default()
                })),
            }
        }))
    }

    /// Answers the call of this name that waits longest, and says whether there was one.
    pub fn settle_call(&self, name: &str, outcome: Result<Value, String>) -> bool {
        let mut waiting = self.waiting.borrow_mut();
        let Some(index) = waiting.iter().position(|(waits, _)| waits == name) else {
            return false;
        };
        let (_, settled) = waiting.remove(index);
        settled.replace(Some(outcome));
        true
    }

    pub fn tell_bulk_progress(&self, progress: &Value) {
        if let Some(listener) = &*self.bulk_progress.borrow() {
            listener(serde_json::from_value(progress.clone()).unwrap());
        }
    }

    /// Lets all work that can go on, go on.
    pub fn run(&self) {
        let mut context = Context::from_waker(Waker::noop());
        for _ in 0..12 {
            let work = std::mem::take(&mut *self.work.borrow_mut());
            let unfinished: Vec<_> = work
                .into_iter()
                .filter_map(|mut work| {
                    work.as_mut()
                        .poll(&mut context)
                        .is_pending()
                        .then_some(work)
                })
                .collect();
            self.work.borrow_mut().splice(0..0, unfinished);
        }
    }

    pub fn wait(&self, milliseconds: i64) {
        let until = self.now.get() + milliseconds;
        loop {
            let due = self
                .timers
                .borrow()
                .iter()
                .filter(|(_, timer)| timer.due <= until)
                .min_by_key(|(id, timer)| (timer.due, **id))
                .map(|(id, _)| *id);
            let Some(id) = due else { break };
            let timer = self.timers.borrow_mut().remove(&id).unwrap();
            self.now.set(timer.due);
            (timer.ring)();
        }
        self.now.set(until);
    }
}

/// A message to the main process is read by its keys, so their order says nothing.
pub fn sorted(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(sorted).collect(),
        Value::Object(members) => {
            let members: BTreeMap<String, Value> = members.into_iter().collect();
            members
                .into_iter()
                .map(|(key, member)| (key, sorted(member)))
                .collect()
        }
        other => other,
    }
}

/// `describeIpcError` for the errors of a scenario. The real one belongs to another crate.
fn describe(error: &CaughtError, fallback: &str) -> String {
    let text = &error.message;
    let text = text
        .strip_prefix("Error invoking remote method '")
        .and_then(|rest| Some(rest.split_once("':")?.1))
        .unwrap_or(text);
    let text = js::trim(text);
    let text = text.strip_prefix("Error: ").unwrap_or(text);
    if text.is_empty() { fallback } else { text }.to_owned()
}

fn sentence(reason: &str) -> String {
    let reason = js::trim(reason);
    if reason.is_empty() {
        return "No reason was given.".to_owned();
    }
    let word: String = reason
        .chars()
        .take_while(|character| !" ,:;".contains(*character))
        .collect();
    let mut text = reason.to_owned();
    if word.chars().all(|character| character.is_ascii_lowercase()) {
        text[..1].make_ascii_uppercase();
    }
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
}

impl Window for FakeWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.work.borrow_mut().push(work);
    }

    fn now(&self) -> i64 {
        self.now.get()
    }

    fn current_project(&self) -> Option<OpenProject> {
        self.project.borrow().clone()
    }

    fn add_toast(&self, toast: Toast) {
        let mut fields = json!({ "title": toast.title, "message": toast.message });
        if let Some(reported) = toast.reported {
            fields["reported"] = json!(reported);
        }
        fields["variant"] = json!(toast.variant);
        if let Some(task) = toast.opens {
            fields["opens"] = json!([task.project_id, task.task_id]);
        }
        self.note(json!(["toast", fields]));
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        let is_refusal = error.name.as_deref() == Some("RefusalError");
        if !is_refusal && !is_ipc_rejection_main_saw(&error.message) {
            self.note(json!(["report", area, operation]));
        }
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        describe(error, "Unknown error")
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        FailureText {
            message: sentence(&describe(error, reason_fallback.unwrap_or("Unknown error"))),
            reported: false,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        sentence(reason)
    }
}

impl SessionWindow for FakeWindow {
    fn spawn_transient(
        &self,
        input: SpawnTransientSessionInput,
    ) -> Answer<SpawnTransientSessionResult> {
        self.call("sessions.spawnTransient", vec![json!(input)])
    }

    fn kill_transient(&self, session_id: &str, respawn: bool) -> Answer<()> {
        let mut arguments = vec![json!(session_id)];
        if respawn {
            arguments.push(json!({ "respawn": true }));
        }
        self.call("sessions.killTransient", arguments)
    }

    fn set_transient_branch(&self, session_id: &str, branch: &str) -> Answer<()> {
        self.call(
            "sessions.setTransientBranch",
            vec![json!(session_id), json!(branch)],
        )
    }

    fn inject_settings(
        &self,
        input: SessionInjectSettingsInput,
    ) -> Answer<SessionInjectSettingsResult> {
        self.call("sessions.injectSettings", vec![json!(input)])
    }

    fn start_shell(&self, project_id: &str, owner: &ShellPaneOwner) -> Answer<Session> {
        self.call("sessions.startShell", vec![json!(project_id), json!(owner)])
    }

    fn worktree_head(&self, path: &str) -> Answer<GitWorktreeHeadResult> {
        self.call("git.worktreeHead", vec![json!({ "path": path })])
    }

    fn save_detail_view_state(
        &self,
        task_id: &str,
        state: &TaskDetailViewState,
        project_id: Option<&str>,
    ) -> Answer<()> {
        self.call(
            "tasks.setDetailViewState",
            vec![json!(task_id), json!(state), json!(project_id)],
        )
    }

    fn crashed_surfaces(&self) -> Answer<IndexMap<String, BrowserCrashKind>> {
        self.call("browser.getCrashedSurfaces", Vec::new())
    }

    fn offscreen_surfaces(&self) -> Answer<Vec<BrowserOffscreenSurface>> {
        self.call("browser.getOffscreenSurfaces", Vec::new())
    }

    fn upsert_session(&self, session: &Shared<Session>) {
        self.sessions.set(|state| {
            upsert_session(state, session);
            if session.status != SessionStatus::Suspended {
                state.spawn_progress.change(|progress| {
                    progress.shift_remove(&session.task_id);
                });
            }
        });
    }

    fn claim_arrival_focus(&self, session_id: &str) {
        self.claim.replace(Some(session_id.to_owned()));
    }

    fn is_task_popped_out(&self, project_id: &str, task_id: &str) -> bool {
        self.popped_out
            .as_ref()
            .is_some_and(|(project, task)| project == project_id && task == task_id)
    }

    fn read_notes_draft(&self, saved: &Value) -> ArtifactNotesDraft {
        serde_json::from_value(saved.clone()).unwrap()
    }

    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64 {
        let id = self.next_timer.get();
        self.next_timer.set(id + 1);
        let due = self.now.get() + i64::from(delay_ms);
        self.timers.borrow_mut().insert(id, Timer { due, ring });
        id
    }

    fn clear_timer(&self, timer: u64) {
        self.timers.borrow_mut().remove(&timer);
    }
}

/// The icons that need nothing loaded (`CORE_ICONS`), of those the scenarios use.
const CORE_ICONS: [&str; 4] = ["layers", "map", "terminal", "zap"];

/// `workflow-refusal.ts` for one workflow. The real one belongs to another crate.
impl FakeWindow {
    fn workflow_of(&self, task: &Task) -> Option<OrUnknown<WorkflowState>> {
        let project_id = self.current_project_id()?;
        let is_here = task.workflow_id.as_deref() == Some("w1")
            && task
                .workflow_project_id
                .as_ref()
                .is_none_or(|home| *home == project_id);
        self.workflow.clone().filter(|_| is_here)
    }

    fn move_refusal(
        &self,
        task: &Task,
        target: Option<&Swimlane>,
        task_stopped: bool,
        from_role: Option<SwimlaneRole>,
    ) -> Option<String> {
        let (workflow_state, target) = (self.workflow_of(task)?, target?);
        let check = WorkflowMoveCheck {
            display_id: task.display_id,
            workflow_title: "The plan",
            workflow_state,
            origin: WorkflowMoveOrigin::Renderer,
            from_swimlane_id: &task.swimlane_id,
            from_role,
            to_swimlane_id: &target.id,
            to_role: role_of(Some(target)),
            mover_is_task_agent: false,
            task_stopped,
        };
        Some(workflow_move_refusal(&check, |_| true)?.show())
    }
}

fn role_of(lane: Option<&Swimlane>) -> Option<SwimlaneRole> {
    lane?.role.as_ref()?.known()
}

impl BoardWindow for FakeWindow {
    fn list_tasks(&self) -> Answer<Vec<Task>> {
        self.call("tasks.list", Vec::new())
    }

    fn list_archived_tasks(&self) -> Answer<Vec<Task>> {
        self.call("tasks.listArchived", Vec::new())
    }

    fn list_archived_preview(&self, limit: u32) -> Answer<BoardArchivedPreview> {
        self.call("tasks.listArchivedPreview", vec![json!(limit)])
    }

    fn create_task(&self, input: &TaskCreateInput, project_id: Option<&str>) -> Answer<Task> {
        self.call("tasks.create", vec![json!(input), json!(project_id)])
    }

    fn update_task(&self, input: &TaskUpdateInput, project_id: Option<&str>) -> Answer<Task> {
        self.call("tasks.update", vec![json!(input), json!(project_id)])
    }

    fn delete_task(&self, task_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.call("tasks.delete", vec![json!(task_id), json!(project_id)])
    }

    fn move_task(&self, input: &TaskMoveInput, project_id: Option<&str>) -> Answer<()> {
        self.call("tasks.move", vec![json!(input), json!(project_id)])
    }

    fn set_runtime_override(
        &self,
        input: &TaskSetRuntimeOverrideInput,
        project_id: Option<&str>,
    ) -> Answer<TaskSetRuntimeOverrideResult> {
        self.call(
            "tasks.setRuntimeOverride",
            vec![json!(input), json!(project_id)],
        )
    }

    fn unarchive_task(&self, input: &TaskUnarchiveInput, project_id: Option<&str>) -> Answer<Task> {
        self.call("tasks.unarchive", vec![json!(input), json!(project_id)])
    }

    fn bulk_delete_tasks(
        &self,
        task_ids: &[String],
        project_id: Option<&str>,
    ) -> Answer<TaskBulkDeleteResult> {
        self.call("tasks.bulkDelete", vec![json!(task_ids), json!(project_id)])
    }

    fn on_bulk_delete_progress(
        &self,
        listener: Box<dyn Fn(TaskBulkDeleteProgress)>,
    ) -> Subscription {
        self.note(json!(["call", "tasks.onBulkDeleteProgress", "a listener"]));
        self.bulk_progress.replace(Some(listener));
        let log = Rc::clone(&self.log);
        Subscription::new(move || log.borrow_mut().push(json!(["stops listening"])))
    }

    fn bulk_unarchive_tasks(
        &self,
        task_ids: &[String],
        target_swimlane_id: &str,
        project_id: Option<&str>,
    ) -> Answer<()> {
        self.call(
            "tasks.bulkUnarchive",
            vec![
                json!(task_ids),
                json!(target_swimlane_id),
                json!(project_id),
            ],
        )
    }

    fn list_swimlanes(&self) -> Answer<Vec<Swimlane>> {
        self.call("swimlanes.list", Vec::new())
    }

    fn create_swimlane(
        &self,
        input: &SwimlaneCreateInput,
        project_id: Option<&str>,
    ) -> Answer<Swimlane> {
        self.call("swimlanes.create", vec![json!(input), json!(project_id)])
    }

    fn update_swimlane(
        &self,
        input: &SwimlaneUpdateInput,
        project_id: Option<&str>,
    ) -> Answer<Swimlane> {
        self.call("swimlanes.update", vec![json!(input), json!(project_id)])
    }

    fn delete_swimlane(&self, swimlane_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.call(
            "swimlanes.delete",
            vec![json!(swimlane_id), json!(project_id)],
        )
    }

    fn reorder_swimlanes(&self, swimlane_ids: &[String], project_id: Option<&str>) -> Answer<()> {
        self.call(
            "swimlanes.reorder",
            vec![json!(swimlane_ids), json!(project_id)],
        )
    }

    fn list_automations(&self, project_id: Option<&str>) -> Answer<Vec<ColumnAutomation>> {
        self.call("automations.list", vec![json!(project_id)])
    }

    fn replace_automations_for_column(
        &self,
        swimlane_id: &str,
        automations: &[AutomationWriteInput],
        project_id: Option<&str>,
    ) -> Answer<()> {
        self.call(
            "automations.replaceForColumn",
            vec![json!(swimlane_id), json!(automations), json!(project_id)],
        )
    }

    fn run_automation_again(
        &self,
        automation_id: &str,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Answer<AutomationRunAgainResult> {
        self.call(
            "automations.runAgain",
            vec![json!(automation_id), json!(task_id), json!(project_id)],
        )
    }

    fn board_profiles(&self, project_id: Option<&str>) -> Answer<Vec<BoardProfile>> {
        self.call("boardConfig.getBoardProfiles", vec![json!(project_id)])
    }

    fn set_board_profiles(
        &self,
        profiles: &[BoardProfile],
        project_id: Option<&str>,
    ) -> Answer<()> {
        self.call(
            "boardConfig.setBoardProfiles",
            vec![json!(profiles), json!(project_id)],
        )
    }

    fn shortcuts(&self) -> Answer<Vec<BoardConfigGetShortcutsResultItem>> {
        self.call("boardConfig.getShortcuts", Vec::new())
    }

    fn last_config_warnings(&self, project_id: &str) -> Answer<Vec<String>> {
        self.call("boardConfig.getLastWarnings", vec![json!(project_id)])
    }

    fn apply_board_config(&self, project_id: &str) -> Answer<Vec<String>> {
        self.call("boardConfig.apply", vec![json!(project_id)])
    }

    fn check_pending_changes(
        &self,
        input: &GitPendingChangesInput,
    ) -> Answer<GitPendingChangesResult> {
        self.call("git.checkPendingChanges", vec![json!(input)])
    }

    fn track_feature_used(&self, feature: &'static str) {
        self.note(json!(["call", "analytics.trackFeatureUsed", feature]));
    }

    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, bool> {
        self.note(json!(["openProject", project_id]));
        let outcome = self.call::<String>("projects.open", vec![json!(project_id)]);
        Box::pin(async { outcome.await.is_ok_and(|outcome| outcome == "opened") })
    }

    fn invalidate_project(&self, project_id: &str) {
        let mut stale = self.stale.borrow_mut();
        if !stale.iter().any(|known| known == project_id) {
            stale.push(project_id.to_owned());
        }
    }

    fn is_first_run_over(&self) -> bool {
        self.is_first_run_over
    }

    fn end_first_run(&self) {
        self.note(json!(["updateConfig", { "hasCompletedFirstRun": true }]));
    }

    fn saved_open_board(&self, project_id: &str) -> Option<String> {
        self.open_boards.borrow().get(project_id).cloned()
    }

    fn save_open_board(&self, project_id: &str, board_id: &str) {
        let board_id = board_id.to_owned();
        let before = self
            .open_boards
            .borrow_mut()
            .insert(project_id.to_owned(), board_id.clone());
        if before.as_ref() != Some(&board_id) {
            self.note(json!(["setOpenBoard", project_id, board_id]));
        }
    }

    fn ensure_icons(&self, names: &[Option<String>]) -> Option<LocalBoxFuture<'static, ()>> {
        let is_missing = names
            .iter()
            .flatten()
            .any(|name| !CORE_ICONS.contains(&name.as_str()));
        assert!(!is_missing || self.has_pending_icons, "{names:?}");
        if let Some(opens) = &self.opens_at_icons {
            self.project.replace(Some(opens.clone()));
        }
        let mut asked = false;
        is_missing.then(|| {
            poll_fn(move |_| {
                if std::mem::replace(&mut asked, true) {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            })
            .boxed_local()
        })
    }

    fn set_spawn_progress(&self, task_id: &str, label: Option<&str>) {
        self.sessions.set(|state| {
            state.spawn_progress.change(|progress| match label {
                Some(label) => drop(progress.insert(task_id.to_owned(), label.to_owned())),
                None => drop(progress.shift_remove(task_id)),
            });
        });
    }

    fn set_pending_command_label(&self, task_id: &str, label: &str) {
        self.sessions.set(|state| {
            state.pending_command_label.change(|labels| {
                labels.insert(task_id.to_owned(), label.to_owned());
            });
        });
    }

    fn clear_pending_command_label(&self, task_id: &str) {
        self.sessions.set(|state| {
            state.pending_command_label.change(|labels| {
                labels.shift_remove(task_id);
            });
        });
    }

    fn sync_sessions(&self) -> LocalBoxFuture<'static, ()> {
        self.note(json!(["syncSessions"]));
        async {}.boxed_local()
    }

    fn refused_board_move(
        &self,
        task: &Task,
        target_swimlane_id: &str,
        swimlanes: &[Shared<Swimlane>],
    ) -> Option<String> {
        if task.workflow_id.is_none() || task.swimlane_id == target_swimlane_id {
            return None;
        }
        let lane = |id: &str| {
            swimlanes
                .iter()
                .find(|lane| lane.id == id)
                .map(|lane| &**lane)
        };
        let column_role = role_of(lane(&task.swimlane_id));
        let state = self.sessions.get();
        let session = state.session_by_task_id.get(&task.id);
        let stopped = is_stopped_on_board(BoardStopFacts {
            column_role,
            session_status: session.map(|session| session.status),
            activity: session.and_then(|session| state.session_activity.get(&session.id).copied()),
            starting: state.spawn_progress.contains_key(&task.id),
        });
        self.move_refusal(task, lane(target_swimlane_id), stopped, column_role)
    }

    fn refuse_restore_if_locked(&self, task: &Task, target: Option<&Swimlane>) -> bool {
        let refusal = self.move_refusal(task, target, false, Some(SwimlaneRole::Done));
        if let Some(refusal) = &refusal {
            self.show_workflow_refusal(task, refusal);
        }
        refusal.is_some()
    }

    fn is_workflow_lock_message(&self, message: &str, task: &Task) -> bool {
        self.workflow_of(task).is_some() && message == "Pause the workflow to move tasks."
    }

    fn show_workflow_refusal(&self, _task: &Task, refusal: &str) {
        self.note(json!(["refused", refusal]));
    }
}
