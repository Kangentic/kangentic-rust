//! The window a scenario runs in. It writes down every call, and answers when the scenario says so.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use futures_util::future::{LocalBoxFuture, poll_fn};
use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BrowserCrashKind, BrowserOffscreenSurface, GitWorktreeHeadResult, Session, SessionInjectSettingsInput,
    SessionInjectSettingsResult, SessionStatus, ShellPaneOwner, SpawnTransientSessionInput,
    SpawnTransientSessionResult, TaskDetailViewState,
};
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::sessions::{SessionWindow, upsert_session};
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::{SessionState, Shared, Store};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::rows::{grow, shrink};

type Settled = Rc<RefCell<Option<Result<Value, String>>>>;

struct Timer {
    due: i64,
    ring: Box<dyn FnOnce()>,
}

pub struct FakeWindow {
    pub log: RefCell<Vec<Value>>,
    pub claim: RefCell<Option<String>>,
    pub project: RefCell<Option<OpenProject>>,
    pub sessions: Store<SessionState>,
    popped_out: Option<(String, String)>,
    replies: Value,
    waiting: RefCell<Vec<(String, Settled)>>,
    work: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    timers: RefCell<BTreeMap<u64, Timer>>,
    next_timer: Cell<u64>,
    now: Cell<i64>,
}

impl FakeWindow {
    pub fn new(sessions: Store<SessionState>, replies: Value, popped_out: Option<(String, String)>) -> Self {
        Self {
            log: RefCell::default(),
            claim: RefCell::default(),
            project: RefCell::default(),
            sessions,
            popped_out,
            replies,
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

    pub fn call<T: DeserializeOwned + 'static>(&self, name: &str, arguments: Vec<Value>) -> Answer<T> {
        let mut entry = vec![json!("call"), json!(name)];
        entry.extend(arguments.into_iter().map(|argument| sorted(shrink(argument))));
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

    /// Lets all work that can go on, go on.
    pub fn run(&self) {
        let mut context = Context::from_waker(Waker::noop());
        for _ in 0..12 {
            let work = std::mem::take(&mut *self.work.borrow_mut());
            let unfinished: Vec<_> = work
                .into_iter()
                .filter_map(|mut work| work.as_mut().poll(&mut context).is_pending().then_some(work))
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
fn sorted(value: Value) -> Value {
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
        if error.name.as_deref() != Some("RefusalError") {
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
    fn spawn_transient(&self, input: SpawnTransientSessionInput) -> Answer<SpawnTransientSessionResult> {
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

    fn inject_settings(&self, input: SessionInjectSettingsInput) -> Answer<SessionInjectSettingsResult> {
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
