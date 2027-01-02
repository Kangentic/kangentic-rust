//! `fixtures/record/sessions.ts`: the messages about sessions, and what the app does when a session tells something.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::ops::Deref;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::terminal_links::resolve_link_path::SessionLinkFacts;
use kangentic_agent_core::adapter::Conversation;
use kangentic_agent_core::transcripts::{ReadFacts, SessionFacts};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::usage::AnalyticsFeature;
use kangentic_automations::AbortController;
use kangentic_config::config::app_config;
use kangentic_db_repositories::RepositoryError;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::ResumeControllers;
use kangentic_ipc_task_lifecycle::agents::queue_snapshot::empty_queue_snapshot;
use kangentic_ipc_task_lifecycle::agents::resume_miss::{FailedResume, ResumeMissOutcome};
use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
use kangentic_pr::linking::LinkPrOptions;
use kangentic_pr::shared::connector::PrLookupCaller;
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_pty_lifecycle::spawn::agent_start_refused::StartRefusal;
use kangentic_pty_sessions::events::{Events, ManagerEvent, Subscription, TurnEnded};
use kangentic_pty_sessions::reports::launch::LaunchRetryOutcome;
use kangentic_pty_sessions::reports::output_class::LaunchOutputClass;
use kangentic_retrieval_index::remote_targets::collect_remote_targets;
use kangentic_shared_domain::pty::ScrollbackInvokeResult;
use kangentic_shared_types::{
    ActivityReason, ActivityState, AppConfig, AssistantMessageTrailEntry, EventType, Number,
    OrUnknown, PermissionMode, PrLinkResult, PtyResizeOrigin, QueueSnapshot, Session, SessionEvent,
    SessionUsage, SpawnSessionInput, StartBlockedReason, StoredCliTarget, SuspendedBy, Task, ipc,
};
use kangentic_transition_engine::cleanup::cleanup_outside::TaskLock;
use kangentic_transition_engine::sessions::session_lifecycle::BrowserHolds;
use kangentic_workflows::agent::agent_app::Settings;
use kangentic_workflows::service::service_app::PauseOutcome;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::conversations::FakeIndex;
use super::system::settings_with;
use super::tasks::AtEnd;
use super::world::{FakeApp, World};
use super::{now, typed};
use crate::app::{
    Failure, SenderPage, SessionPathContext, Sessions, TaskLocks, TaskWriteAnnouncer,
};
use crate::sessions::parts::*;
use crate::sessions::trail::read_trail;
use crate::sessions::{AppSessions, SessionParts, mark_own_call_idle};
use crate::task_parts::Work;
use kangentic_port_fixtures::Log;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionWorld {
    #[serde(flatten)]
    world: World,
    #[serde(default)]
    window_gone: bool,
}

/// The resumes of a task, each with its number.
type Resumes = Vec<(usize, AbortController)>;

/// A resume of its own, which is over once the second part is dropped.
type OtherResume = (AbortController, Box<dyn Any>);

/// The app around the messages.
struct Outside {
    fake: Rc<FakeApp>,
    window_gone: Cell<bool>,
    /// The pages there are.
    pages: RefCell<HashSet<u64>>,
    /// `session-resume-controllers.ts`
    resumes: Rc<RefCell<HashMap<String, Resumes>>>,
    count: Cell<usize>,
}

impl Deref for Outside {
    type Target = FakeApp;

    fn deref(&self) -> &FakeApp {
        &self.fake
    }
}

impl Outside {
    /// An answer as the port's own type.
    fn answer<T: DeserializeOwned + 'static>(&self, name: &str, values: Value) -> Work<'static, T> {
        let answer = self.later(name, values);
        Box::pin(async move { Ok(typed(answer.await?)) })
    }

    /// An answer that may be missing.
    fn answer_or<T: DeserializeOwned + 'static>(
        &self,
        name: &str,
        values: Value,
        missing: T,
    ) -> Work<'static, T> {
        let answer = self.answer::<Option<T>>(name, values);
        Box::pin(async move { Ok(answer.await?.unwrap_or(missing)) })
    }

    fn done(&self, name: &str, values: Value) -> Work<'static, ()> {
        let answer = self.later(name, values);
        Box::pin(async move { answer.await.map(drop) })
    }

    fn is(&self, name: &str, first: &str) -> bool {
        self.quiet(name, first).unwrap_or_default()
    }

    /// One of the four caches.
    fn read<T: DeserializeOwned>(
        &self,
        name: &str,
        project_id: Option<&str>,
    ) -> IndexMap<String, T> {
        let read: Option<_> = self.tell("read", json!([name, project_id]));
        read.unwrap_or_default()
    }

    /// The same, where the recording may have an answer that needs no word.
    fn read_quietly<T: DeserializeOwned>(&self, quiet: &str, name: &str) -> IndexMap<String, T> {
        self.quiet(quiet, "")
            .unwrap_or_else(|| self.read(name, None))
    }
}

impl Sessions for Outside {
    fn list(&self) -> Vec<Session> {
        self.fake.list()
    }

    fn get(&self, session_id: &str) -> Option<Session> {
        Sessions::get(&*self.fake, session_id)
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.fake.agent_name(session_id)
    }

    fn cli_target(&self, _: &str) -> Option<StoredCliTarget> {
        unreachable!()
    }

    fn home_account_id(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn path_context(&self, session_id: &str) -> Option<SessionPathContext> {
        let context: Value = self.quiet("path-context", session_id)?;
        Some(SessionPathContext {
            cli_target: typed(context["cliTarget"].clone()),
            ..self.fake.path_context(session_id)?
        })
    }

    fn reported_plan_mode(&self, _: &str) -> Option<bool> {
        unreachable!()
    }

    fn end_command_terminal(&self, _: &str) {
        unreachable!()
    }

    fn end_shell_pane(&self, _: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

impl LiveSessions for Outside {
    fn project_of(&self, session_id: &str) -> Option<String> {
        let session = Sessions::get(self, session_id);
        session
            .map(|session| session.project_id)
            .or_else(|| self.quiet("project-of", session_id))
    }

    fn task_of(&self, session_id: &str) -> Option<String> {
        Some(Sessions::get(self, session_id)?.task_id)
    }

    fn permission_mode(&self, session_id: &str) -> Option<OrUnknown<PermissionMode>> {
        self.quiet("permission-mode", session_id)
    }

    fn spawn(&self, input: SpawnSessionInput) -> Work<'static, Session> {
        self.answer("spawn", json!([input]))
    }

    fn kill(&self, session_id: &str) -> Result<(), Failure> {
        self.ask("kill", json!([session_id])).map(drop)
    }

    fn suspend(&self, session_id: &str, by: SuspendedBy) -> Work<'static, ()> {
        self.done("suspend", json!([session_id, by]))
    }

    fn remove_of_task(&self, task_id: &str) {
        self.tell("remove-of-task", json!([task_id, true]))
    }

    fn scrollback(&self, session_id: &str) -> Work<'static, String> {
        self.answer("scrollback", json!([session_id]))
    }

    fn scrollback_for_page(
        &self,
        session_id: &str,
        page: u64,
        request: u64,
    ) -> Work<'static, ScrollbackInvokeResult> {
        self.answer("scrollback-for-page", json!([session_id, page, request]))
    }

    fn usage(&self, project_id: Option<&str>) -> IndexMap<String, SessionUsage> {
        self.read("usage", project_id)
    }

    fn activity(&self, project_id: Option<&str>) -> IndexMap<String, ActivityState> {
        self.read("activity", project_id)
    }

    fn activity_reasons(&self, project_id: Option<&str>) -> IndexMap<String, ActivityReason> {
        self.read("reasons", project_id)
    }

    fn events(&self, project_id: Option<&str>) -> IndexMap<String, Vec<SessionEvent>> {
        self.read("events", project_id)
    }

    fn usage_of(&self, session_id: &str) -> Option<SessionUsage> {
        self.read_quietly("used", "usage").swap_remove(session_id)
    }

    fn activity_of(&self, session_id: &str) -> Option<ActivityState> {
        self.read_quietly("active", "activity")
            .swap_remove(session_id)
    }

    fn is_focused(&self, session_id: &str) -> bool {
        let focused: Option<Vec<String>> = self.quiet("focused", "");
        focused.is_some_and(|focused| focused.iter().any(|id| id == session_id))
    }

    fn set_focused(&self, session_ids: &[String], page: u64) {
        self.tell("set-focused", json!([session_ids, page]))
    }

    fn set_mounted(&self, session_ids: &[String], page: u64) {
        self.tell("set-mounted", json!([session_ids, page]))
    }

    fn clear_focused(&self, page: u64) {
        self.tell("clear-focused", json!([page]))
    }

    fn page_connected(&self, page: u64) {
        self.tell("attach-port", json!([page]))
    }

    fn page_disconnected(&self, page: u64) {
        self.tell("detach-port", json!([page]))
    }

    fn is_task_open(&self, session_id: &str) -> bool {
        self.is("task-open", session_id)
    }

    fn pending_draft(&self, session_id: &str) -> Option<String> {
        self.quiet("draft", session_id)
    }

    fn has_background_shells(&self, session_id: &str) -> bool {
        let shells: Option<Vec<Value>> = self.quiet("shells", session_id);
        shells.is_some_and(|shells| !shells.is_empty())
    }

    fn tool_calls(&self, session_id: &str) -> Number {
        self.quiet("tool-calls", session_id)
            .unwrap_or_else(|| Number::new(0.0))
    }

    fn raw_scrollback(&self, session_id: &str) -> Work<'static, String> {
        self.answer_or("raw-scrollback", json!([session_id]), String::new())
    }

    fn output_class(&self, session_id: &str) -> Work<'static, Option<LaunchOutputClass>> {
        let class = self.answer::<Option<String>>("output-class", json!([session_id]));
        Box::pin(async move {
            Ok(class
                .await?
                .map(|class| LaunchOutputClass::from_text(&class).unwrap()))
        })
    }

    fn note_exited_at_start(&self, session_id: &str) {
        self.tell("note-exited-at-start", json!([session_id]))
    }

    fn mark_start_blocked(&self, session_id: &str, reason: StartBlockedReason) {
        self.tell("mark-start-blocked", json!([session_id, reason]))
    }

    fn retry_reporter(&self, session_id: &str) -> Rc<dyn Fn(LaunchRetryOutcome)> {
        let (fake, session_id) = (self.fake.clone(), session_id.to_owned());
        Rc::new(move |outcome| fake.tell("retry-outcome", json!([session_id, outcome])))
    }

    fn may_retry(&self, session_id: &str) -> Work<'static, bool> {
        self.answer_or("may-retry", json!([session_id]), true)
    }

    fn retire(&self, session_id: &str) {
        self.tell("retire", json!([session_id]))
    }

    fn retire_refused(&self, session_id: &str) {
        self.tell("retire-refused", json!([session_id]))
    }

    fn park_failed_launch(&self, session_id: &str) -> bool {
        let parked: Option<bool> = self.tell("park-launch", json!([session_id]));
        parked.unwrap_or(true)
    }

    fn shell_died_before_launch(&self, session_id: &str) -> bool {
        self.is("shell-died", session_id)
    }

    fn trail_read_landed(&self, _: &str) {
        unreachable!()
    }

    fn trail_read_dropped(&self, _: &str) {
        unreachable!()
    }
}

fn message(channel: &str, values: &[Value]) -> Value {
    let channel = std::iter::once(json!(channel));
    channel.chain(values.iter().cloned()).collect()
}

impl SessionWindows for Outside {
    fn is_closed(&self) -> bool {
        self.window_gone.get()
    }

    fn broadcast(&self, channel: &str, values: &[Value]) {
        self.tell("broadcast", message(channel, values))
    }

    fn send(&self, channel: &str, values: &[Value]) {
        self.tell("send", message(channel, values))
    }
}

impl PagePorts for Outside {
    fn is_there(&self, page: u64) -> bool {
        self.pages.borrow().contains(&page)
    }

    fn post(&self, page: u64) -> Result<(), Failure> {
        #[derive(Deserialize)]
        struct Fails {
            closes: bool,
        }
        let fails: Option<Fails> = self.tell("post-port", json!([page, ipc::PTY_PORT]));
        let Some(fails) = fails else {
            return Ok(());
        };
        if fails.closes {
            self.pages.borrow_mut().remove(&page);
        }
        self.bench.log(json!(["close-port"]));
        Err("The page is gone".into())
    }

    fn report_failure(&self) {
        self.bench.log(json!(["port-failure"]));
    }
}

impl TaskLocks for Outside {
    fn lock(&self, task_id: &str) -> LocalBoxFuture<'static, TaskLock> {
        let locking = self.later("lock", json!([task_id]));
        let end = AtEnd::new(&self.bench, json!(["unlock", task_id]));
        Box::pin(async move {
            locking.await.unwrap();
            Box::new(end) as TaskLock
        })
    }
}

impl TaskPauses for Outside {
    fn pause(&self, task_id: &str, request: PauseRequest) -> Work<'static, PauseOutcome> {
        let asked = json!([
            task_id,
            request.project_id,
            request.suspended_by,
            request.still_eligible.is_some()
        ]);
        let told = self.later("pause", asked);
        let (fake, task_id) = (self.fake.clone(), task_id.to_owned());
        Box::pin(async move {
            match told.await?.as_str() {
                Some("paused") => return Ok(PauseOutcome::Paused),
                Some("declined") => return Ok(PauseOutcome::Declined),
                Some("not-live") => return Ok(PauseOutcome::NotLive),
                Some(other) => panic!("{other} is no end of a pause"),
                None => {}
            }
            let Some(live) = fake.quiet::<Session>("live", &task_id) else {
                return Ok(PauseOutcome::NotLive);
            };
            if request
                .still_eligible
                .is_some_and(|is_eligible| !is_eligible(&live))
            {
                return Ok(PauseOutcome::Declined);
            }
            if let Some(Err(error)) = request.on_accepted.map(|accept| accept()) {
                fake.bench.log(json!(["accept-failed", error.to_string()]));
            }
            Ok(PauseOutcome::Paused)
        })
    }
}

/// What a resume does before it ends.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Resumed {
    failed: bool,
    nothing: Option<String>,
    refuses: Option<String>,
    throws: Option<String>,
    session: Option<String>,
}

impl TaskResumes for Outside {
    fn resume(&self, task_id: &str, request: ResumeRequest) -> Work<'static, Option<Session>> {
        let asked = json!([
            task_id,
            request.project_id,
            request.prompt,
            request.start_path
        ]);
        let told = self.answer::<Option<Resumed>>("resume", asked);
        let fake = self.fake.clone();
        Box::pin(async move {
            let told = told.await?.unwrap_or_default();
            if told.failed
                && let Some(on_failed) = request.on_failed
            {
                on_failed();
            }
            if let Some(nothing) = told.nothing
                && let Some(tell) = request.on_nothing_started
            {
                tell(match nothing.as_str() {
                    "live" => NothingStarted::Live,
                    "start_failed" => NothingStarted::StartFailed,
                    other => panic!("{other} is no reason"),
                });
            }
            if let Some(refusal) = told.refuses {
                return Err(RefusalError::new(refusal).into());
            }
            if let Some(failure) = told.throws {
                return Err(failure.into());
            }
            Ok(told.session.and_then(|id| Sessions::get(&*fake, &id)))
        })
    }

    fn resume_on_open(&self, task_id: &str, project_id: Option<&str>) -> Work<'static, ()> {
        self.done("resume-on-open", json!([task_id, project_id]))
    }
}

impl ResumeControllers for Outside {
    fn register(&self, task_id: &str, controller: &AbortController) -> Box<dyn Any> {
        struct Release(Box<dyn Fn()>);
        impl Drop for Release {
            fn drop(&mut self) {
                (self.0)();
            }
        }
        let number = self.count.replace(self.count.get() + 1);
        let mut resumes = self.resumes.borrow_mut();
        let of_task = resumes.entry(task_id.to_owned()).or_default();
        of_task.push((number, controller.clone()));
        let (resumes, task_id) = (self.resumes.clone(), task_id.to_owned());
        Box::new(Release(Box::new(move || {
            let mut resumes = resumes.borrow_mut();
            if let Some(of_task) = resumes.get_mut(&task_id) {
                of_task.retain(|(own, _)| *own != number);
            }
        })))
    }
}

impl RunningResumes for Outside {
    fn abort(&self, task_id: &str) {
        for (_, controller) in self.resumes.borrow().get(task_id).into_iter().flatten() {
            controller.abort();
        }
    }

    fn is_in_flight(&self, task_id: &str) -> bool {
        let resumes = self.resumes.borrow();
        resumes
            .get(task_id)
            .is_some_and(|resumes| !resumes.is_empty())
    }
}

impl TaskSessionRefs for Outside {
    fn reconcile(&self, project_id: &str, task_id: &str) -> Result<Option<Session>, Failure> {
        self.ask("reconcile", json!([project_id, task_id]))
            .map(typed)
    }
}

/// `SqliteError`
fn sqlite_failure(code: &str) -> rusqlite::Error {
    let code = match code {
        "SQLITE_BUSY" => rusqlite::ffi::SQLITE_BUSY,
        "SQLITE_FULL" => rusqlite::ffi::SQLITE_FULL,
        other => panic!("{other} is not one of the recordings"),
    };
    let message = Some("database is locked".to_owned());
    rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), message)
}

impl TaskMoves for Outside {
    fn move_task(&self, asked: SessionMove) -> Work<'static, ()> {
        let mut options = Map::new();
        options.insert(
            "continuationPrompt".to_owned(),
            json!(asked.continuation_prompt),
        );
        if let Some(from) = asked.expected_from_swimlane_id {
            options.insert("expectedFromSwimlaneId".to_owned(), json!(from));
        }
        let to = json!({ "taskId": asked.task_id, "targetSwimlaneId": asked.target_swimlane_id });
        let asked = json!([
            to,
            asked.origin,
            asked.project_id,
            asked.project_path,
            options
        ]);
        let failure = self.answer::<Option<String>>("move", asked);
        Box::pin(async move {
            match failure.await? {
                // As the tables of a project give it.
                Some(code) => Err(RepositoryError::from(sqlite_failure(&code)).into()),
                None => Ok(()),
            }
        })
    }
}

impl KeptOfSessions for Outside {
    fn grid(&self, session_id: &str, grid: Grid, origin: PtyResizeOrigin) {
        self.tell(
            "persist-grid",
            json!([session_id, grid.cols, grid.rows, origin]),
        )
    }

    fn path_of_usage(&self, session_id: &str, usage: &SessionUsage) {
        self.tell("usage-path", json!([session_id, usage.transcript_path]))
    }

    fn path_of_hook(&self, session_id: &str, path: &str) {
        self.tell("hook-path", json!([session_id, path]))
    }

    fn forget_path(&self, session_id: &str) {
        self.tell("forget-path", json!([session_id]))
    }
}

impl OwnCalls for Outside {
    fn is_in_own_call(&self, session_id: &str) -> bool {
        self.is("own-call", session_id)
    }
}

impl RunMetrics for Outside {
    fn capture(&self, run: EndedRun<'_>) -> Result<(), Failure> {
        let asked = json!([
            run.project_id,
            run.session_id,
            run.record_id,
            run.started_at,
            run.session_type
        ]);
        self.ask("capture-metrics", asked).map(drop)
    }

    fn refine_tokens(&self, run: EndedRun<'_>) {
        self.tell(
            "refine-tokens",
            json!([run.project_id, run.session_id, run.record_id]),
        )
    }

    fn refine_tool_counts(&self, run: EndedRun<'_>) {
        self.tell(
            "refine-tool-counts",
            json!([run.project_id, run.session_id, run.record_id]),
        )
    }

    fn default_base_branch(&self, project_path: Option<&str>) -> String {
        let branch = self.quiet("base-branch", project_path.unwrap_or("none"));
        branch.unwrap_or_else(|| "main".to_owned())
    }

    fn churn(&self, run: EndedRun<'_>, task: &Task, project_path: Option<&str>, base_branch: &str) {
        self.tell(
            "churn",
            json!([
                run.project_id,
                task.id,
                run.record_id,
                project_path,
                base_branch
            ]),
        )
    }

    fn tool_result_tokens(
        &self,
        project_id: Option<&str>,
        session_id: &str,
    ) -> Work<'static, Option<IndexMap<String, Number>>> {
        self.answer("tool-tokens", json!([session_id, project_id.is_some()]))
    }
}

impl SessionPullRequests for Outside {
    fn link(&self, asked: LinkPrOptions) -> Work<'static, PrLinkResult> {
        let mut options = Map::new();
        let mut give = |name: &str, value: Value| {
            if !value.is_null() && value != json!(false) {
                options.insert(name.to_owned(), value);
            }
        };
        give("projectId", json!(asked.project_id));
        give("taskId", json!(asked.task_id));
        give("sessionId", json!(asked.session_id));
        give("branchName", json!(asked.branch_name));
        give("scrollback", json!(asked.scrollback));
        give("force", json!(asked.force));
        give("bypassThrottle", json!(asked.bypass_throttle));
        give(
            "preserveLinkOnNotFound",
            json!(asked.preserve_link_on_not_found),
        );
        let caller = match asked.caller {
            PrLookupCaller::Person => "person",
            PrLookupCaller::LinkPass => "link_pass",
            _ => panic!("nobody here asks as somebody else"),
        };
        give("caller", json!(caller));
        let result = self.later("link-pr", json!([options]));
        Box::pin(async move {
            let result = result.await?;
            Ok(PrLinkResult {
                status: typed(result["status"].clone()),
                task: typed(result["task"].clone()),
                message: typed(result["message"].clone()),
            })
        })
    }

    fn link_when_due(&self, task_id: &str, project_id: &str) {
        self.tell("auto-link", json!([task_id, project_id]))
    }

    fn record_pushed_branch(&self, session_id: &str, branch: &str) -> Work<'static, ()> {
        self.done("pushed-branch", json!([session_id, branch]))
    }
}

impl SessionCounts for FakeApp {
    fn feature(&self, feature: AnalyticsFeature) {
        self.tell("feature", json!([feature.as_str()]))
    }
}

/// An adapter with only what the recording gives it.
struct FakeAgent {
    outside: Rc<Outside>,
    has: Map<String, Value>,
}

/// Holds the app of [`StartedAgents`], whose agents hold it too.
struct Agents(Rc<Outside>);

impl Agents {
    fn find(&self, known: &str, name: &str) -> Option<Rc<dyn StartedAgent>> {
        Some(Rc::new(FakeAgent {
            has: self.0.quiet(known, name)?,
            outside: self.0.clone(),
        }))
    }
}

impl StartedAgents for Agents {
    fn get(&self, name: &str) -> Option<Rc<dyn StartedAgent>> {
        self.find("agents", name)
    }

    fn get_by_session_type(&self, session_type: &str) -> Option<Rc<dyn StartedAgent>> {
        self.find("agents-of-type", session_type)
    }
}

impl FakeAgent {
    fn says(&self, name: &str, output: &str, event: &str) -> Option<String> {
        let answer = self.has.get(name)?;
        self.outside.bench.log(json!([event, output]));
        typed(answer.clone())
    }

    fn has(&self, name: &str) -> bool {
        self.has.get(name).is_some_and(|has| has == &json!(true))
    }
}

impl StartedAgent for FakeAgent {
    fn describes_startup_failure(&self) -> bool {
        self.has.contains_key("names")
    }

    fn describe_startup_failure(&self, output: &str) -> Option<String> {
        self.says("names", output, "names-failure")
    }

    fn user_setup_line(&self, output: &str) -> Option<String> {
        self.says("setup", output, "names-setup")
    }

    fn locate_history(&self, conversation: Conversation) -> Work<'static, Option<String>> {
        let asked = json!([
            conversation.agent_session_id,
            conversation.cwd,
            place(conversation.place.as_ref()),
            conversation.reported_path
        ]);
        self.outside.answer("locate", asked)
    }

    fn locate_resume_history(
        &self,
        conversation: Conversation,
    ) -> Option<Work<'static, Option<String>>> {
        assert_eq!(conversation.reported_path, None);
        let asked = json!([
            conversation.agent_session_id,
            conversation.cwd,
            place(conversation.place.as_ref())
        ]);
        self.has("resume")
            .then(|| self.outside.answer("locate-resume", asked))
    }

    fn running_home_may_hold(
        &self,
        agent_session_id: &str,
        of: Option<&CliPlace>,
    ) -> Option<Work<'static, bool>> {
        let asked = json!([agent_session_id, place(of)]);
        self.has("home")
            .then(|| self.outside.answer_or("home-may-hold", asked, false))
    }
}

fn place(place: Option<&CliPlace>) -> Value {
    let distro = place.map(|place| match place {
        CliPlace::Wsl(place) => &place.distro,
        CliPlace::Ssh(_) => panic!("no recording has a host"),
    });
    json!(distro)
}

impl StartNotices for Outside {
    fn blocked(
        &self,
        task: &Task,
        step: SpawnFailureStep,
        error: &(dyn Error + 'static),
        project_id: &str,
    ) -> Result<(), Failure> {
        assert_eq!(step, SpawnFailureStep::Agent);
        let asked = json!([task.id, "agent", error.to_string(), project_id, "board"]);
        self.ask("spawn-blocked", asked).map(drop)
    }
}

impl LaunchAccounts for Outside {
    fn note_output_class(
        &self,
        output_class: Option<LaunchOutputClass>,
        account_id: Option<&str>,
    ) -> Result<(), Failure> {
        self.ask("not-signed-in", json!([output_class, account_id]))
            .map(drop)
    }
}

impl ResumeMissMarks for Outside {
    fn mark(&self, failed: FailedResume<'_>) -> Work<'static, ResumeMissOutcome> {
        let failed = json!([{
            "sessionId": failed.session_id, "taskId": failed.task_id, "projectId": failed.project_id,
        }]);
        let outcome = self.answer::<Option<String>>("resume-miss", failed);
        Box::pin(async move {
            Ok(match outcome.await?.as_deref() {
                None => ResumeMissOutcome::NotAMiss,
                Some("left_unmarked") => ResumeMissOutcome::LeftUnmarked,
                Some("host_retry") => ResumeMissOutcome::HostRetry,
                Some(other) => panic!("{other} is not one of the recordings"),
            })
        })
    }
}

impl IdleTasks for Outside {
    fn is_under_recovery(&self, task_id: &str) -> bool {
        self.is("recovering", task_id)
    }

    fn is_waiting_at_limit(&self, session_id: &str) -> bool {
        self.is("at-limit", session_id)
    }

    fn cancel_typing(&self, task_id: &str) {
        self.tell("cancel-keys", json!([task_id]))
    }

    fn supersede_deliveries(&self, task_id: &str) {
        self.tell("supersede", json!([task_id]))
    }

    fn start_parked_stop(&self, project_id: &str, task_id: &str) {
        self.tell("parked-stop", json!([project_id, task_id]))
    }
}

impl QueueReads for Outside {
    fn snapshot(&self) -> Result<QueueSnapshot, Failure> {
        let Some(queue) = self.quiet::<Value>("queue", "") else {
            return Ok(empty_queue_snapshot());
        };
        match queue["$throws"].as_str() {
            Some(message) => Err(message.into()),
            None => Ok(typed(queue)),
        }
    }
}

fn link_facts(facts: &SessionLinkFacts) -> Value {
    json!({
        "shell": facts.shell,
        "commandCwd": facts.command_cwd,
        "cliTarget": facts.cli_target,
        "runsOnRemoteServer": facts.runs_on_remote_server,
    })
}

impl LinkPaths for Outside {
    fn present(
        &self,
        printed_paths: Vec<String>,
        facts: SessionLinkFacts,
    ) -> Work<'static, Vec<bool>> {
        self.answer("present-paths", json!([printed_paths, link_facts(&facts)]))
    }

    fn reveal(&self, printed_path: String, facts: SessionLinkFacts) -> Work<'static, bool> {
        self.answer("reveal-path", json!([printed_path, link_facts(&facts)]))
    }
}

impl MessageTrails for Outside {
    fn event(&self, session_id: &str, event_type: &OrUnknown<EventType>) {
        self.tell("trail", json!(["event", session_id, event_type]))
    }

    fn session_changed(&self, session_id: &str) {
        self.tell("trail", json!(["changed", session_id]))
    }

    fn session_removed(&self, session_id: &str) {
        self.tell("trail", json!(["removed", session_id]))
    }

    fn agent_session_id(&self, session_id: &str, agent_session_id: &str) {
        self.tell("trail", json!(["agent-id", session_id, agent_session_id]))
    }

    fn snapshot(&self) -> IndexMap<String, Vec<AssistantMessageTrailEntry>> {
        self.quiet("trails", "").unwrap_or_default()
    }
}

/// The recordings leave out who looks for artifacts, so what is heard is only written down for one test.
impl ArtifactNews for Outside {
    fn published(&self, session_id: &str, urls: &[String], title: Option<&str>) {
        self.tell("artifact-links", json!([session_id, urls, title]))
    }

    fn turn_ended(
        &self,
        session_id: &str,
        task_id: &str,
        project_id: &str,
    ) -> LocalBoxFuture<'static, ()> {
        let looked = self.done("turn-ended", json!([session_id, task_id, project_id]));
        Box::pin(async move { looked.await.unwrap() })
    }
}

impl WorkflowRefresh for Outside {
    fn session_changed(&self, session_id: &str, _: &Session) {
        self.tell("refresh-workflow", json!(["changed", session_id]))
    }

    fn session_removed(&self, session_id: &str, _: &Session) {
        self.tell("refresh-workflow", json!(["removed", session_id]))
    }
}

impl Settings for Outside {
    fn effective(&self, project_path: &str) -> Rc<AppConfig> {
        Rc::new(app_config(&settings_with(
            self.quiet("effective", project_path),
        )))
    }

    fn global(&self) -> Rc<AppConfig> {
        self.effective("none")
    }

    fn default_base_branch(&self, _: &str) -> String {
        unreachable!()
    }
}

/// `session-lifecycle.ts` has recordings of its own for what the browser holds.
struct NoBrowser;

impl BrowserHolds for NoBrowser {
    fn destroy_lanes(&self, _: &str) -> Result<(), Caught> {
        Ok(())
    }

    fn clear_pane_reasons(&self, _: &str) {}

    fn release_overrides(&self, _: &str) {}
}

struct App {
    outside: Rc<Outside>,
    sessions: Rc<AppSessions>,
    events: Events,
    _listening: Vec<Subscription>,
    /// The other resumes that go on.
    others: RefCell<HashMap<String, OtherResume>>,
}

fn app(bench: &Rc<Bench>, world: SessionWorld) -> App {
    let fake = FakeApp::new(bench, world.world);
    let pages: Option<HashSet<u64>> = fake.quiet("pages", "");
    let outside = Rc::new(Outside {
        window_gone: Cell::new(world.window_gone),
        pages: RefCell::new(pages.unwrap_or_default()),
        resumes: Rc::default(),
        count: Cell::new(0),
        fake: fake.clone(),
    });
    let sessions = AppSessions::new(SessionParts {
        sessions: outside.clone(),
        repos: fake.repos(),
        windows: outside.clone(),
        ports: outside.clone(),
        locks: outside.clone(),
        pauses: outside.clone(),
        resumes: outside.clone(),
        running_resumes: outside.clone(),
        session_refs: outside.clone(),
        moves: outside.clone(),
        kept: outside.clone(),
        own_calls: outside.clone(),
        metrics: outside.clone(),
        pull_requests: outside.clone(),
        counts: fake.clone(),
        agents: Rc::new(Agents(outside.clone())),
        notices: outside.clone(),
        accounts: outside.clone(),
        resume_misses: outside.clone(),
        idle_tasks: outside.clone(),
        queue: outside.clone(),
        links: outside.clone(),
        trails: outside.clone(),
        artifacts: outside.clone(),
        workflows: outside.clone(),
        profiles: fake.clone(),
        settings: outside.clone(),
        browser: Rc::new(NoBrowser),
        retrieval: FakeIndex::named(&fake, "worker"),
        announcer: TaskWriteAnnouncer {
            window: fake.clone(),
            board_events: fake.clone(),
            app: fake.clone(),
            reports: fake.clone(),
        },
        app: fake.clone(),
        reports: fake,
        timers: bench.timers.clone(),
        background: bench.clone(),
    });
    let events = Events::default();
    App {
        outside,
        _listening: sessions.listen(&events),
        sessions,
        events,
        others: RefCell::default(),
    }
}

/// What the session manager tells under this name.
fn told(event: &str, values: &Values<'_>) -> ManagerEvent {
    let session_id = || values.text(0);
    match event {
        "renderer-ports-lost" => ManagerEvent::RendererPortsLost {
            renderer_ids: values.get(0),
        },
        "pty-resize" => ManagerEvent::PtyResize {
            session_id: session_id(),
            grid: Grid {
                cols: values.get(1),
                rows: values.get(2),
            },
            origin: values
                .get::<Option<_>>(3)
                .unwrap_or(PtyResizeOrigin::Desktop),
        },
        "first-output" => ManagerEvent::FirstOutput {
            session_id: session_id(),
        },
        "usage" => ManagerEvent::Usage {
            session_id: session_id(),
            usage: values.get(1),
        },
        "transcript-path" => ManagerEvent::TranscriptPath {
            session_id: session_id(),
            path: values.get(1),
        },
        "activity-reason" => ManagerEvent::ActivityReason {
            session_id: session_id(),
            activity: values.get(1),
            reason: values.get(2),
        },
        "activity" => ManagerEvent::Activity {
            session_id: session_id(),
            activity: values.get(1),
            reason: values.get(2),
        },
        "event" => ManagerEvent::Event {
            session_id: session_id(),
            event: values.get(1),
        },
        "session-changed" => ManagerEvent::SessionChanged {
            session_id: session_id(),
            session: values.get(1),
        },
        "session-removed" => ManagerEvent::SessionRemoved {
            session_id: session_id(),
            session: values.get(1),
        },
        "queue-changed" => ManagerEvent::QueueChanged,
        "idle-timeout" => ManagerEvent::IdleTimeout {
            session_id: session_id(),
            task_id: values.get(1),
            minutes: values.get(2),
        },
        "agent-session-id" => ManagerEvent::AgentSessionId {
            session_id: session_id(),
            task_id: values.get(1),
            project_id: values.get(2),
            agent_session_id: values.get(3),
        },
        "launch-ended-before-agent-ran" => ManagerEvent::LaunchEndedBeforeAgentRan {
            session_id: session_id(),
            project_id: values.get(1),
            task_id: values.get(2),
        },
        "launch-ended-agent-unseen" => ManagerEvent::LaunchEndedAgentUnseen {
            session_id: session_id(),
            project_id: values.get(1),
            task_id: values.get(2),
        },
        "agent-absent" => ManagerEvent::AgentAbsent {
            session_id: session_id(),
            session: values.get(1),
        },
        "agent-never-started" => ManagerEvent::AgentNeverStarted {
            session_id: session_id(),
            session: values.get(1),
        },
        "exit" => ManagerEvent::Exit {
            session_id: session_id(),
            exit_code: values.get(1),
            intentional: values.get(2),
        },
        "pr-candidate" => ManagerEvent::PullRequestCandidate {
            session_id: session_id(),
            scrollback: values.get(1),
        },
        "branch-pushed" => ManagerEvent::BranchPushed {
            session_id: session_id(),
            branch: values.get(1),
        },
        "plan-exit" => ManagerEvent::PlanExit {
            session_id: session_id(),
        },
        other => panic!("nothing hears {other}"),
    }
}

/// A message of a page.
fn send(app: &App, page: u32, is_gone: bool, channel: &str, values: &Values<'_>) -> Answer {
    let sessions = app.sessions.clone();
    let id: Option<String> = match channel {
        "session:spawn" | "session:setFocused" | "session:setMounted" => None,
        _ => values.get(0),
    };
    let id = id.unwrap_or_default();
    let second: Value = values.get(1);
    let named = |index: usize| values.get::<Option<String>>(index);
    let project_id = named_project(channel, values);
    let sender = SenderPage {
        id: page,
        is_destroyed: is_gone,
    };
    let page = u64::from(page);
    match channel {
        "session:spawn" => {
            let input: SpawnSessionInput = values.get(0);
            Answer::later(async move {
                Ok(json!(
                    sessions.spawn_session(input, project_id.as_deref()).await?
                ))
            })
        }
        // Without a task there is no line to wait in, and the original answers at once.
        "session:kill"
            if app
                .outside
                .task_of(&id)
                .is_none_or(|task_id| task_id.is_empty()) =>
        {
            match sessions.kill(&id).now_or_never().unwrap() {
                Ok(()) => Answer::Nothing,
                Err(error) => Answer::Now(Err(error)),
            }
        }
        "session:kill" => Answer::later(async move { Ok(json!(sessions.kill(&id).await?)) }),
        "session:getScrollback" => Answer::later(async move {
            Ok(match second.as_u64() {
                Some(request) => json!(sessions.scrollback_for_page(&id, page, request).await?),
                None => json!(sessions.scrollback(&id).await?),
            })
        }),
        "session:getUsage" => now(sessions.usage(named(0).as_deref())),
        "session:getActivity" => now(sessions.activity(named(0).as_deref())),
        "session:getActivityReasons" => now(sessions.activity_reasons(named(0).as_deref())),
        "session:getEventsCache" => now(sessions.events(named(0).as_deref())),
        "session:reconcile" => {
            let session = sessions.reconcile(&id, project_id.as_deref());
            Answer::Now(session.map(|session| json!(session)))
        }
        "session:resolveLinkPaths" => {
            let paths = typed(second);
            Answer::later(async move { Ok(json!(sessions.resolve_link_paths(&id, paths).await?)) })
        }
        "session:revealLinkPath" => {
            let path = typed(second);
            Answer::later(async move { Ok(json!(sessions.reveal_link_path(&id, path).await?)) })
        }
        "session:getSummary" => Answer::Now(sessions.summary(&id).map(|summary| json!(summary))),
        "session:listSummaries" => {
            Answer::later(async move { Ok(json!(sessions.summaries().await?)) })
        }
        "session:getToolResultTokens" => {
            Answer::later(async move { Ok(json!(sessions.tool_result_tokens(&id).await?)) })
        }
        "session:getMessageTrails" => now(sessions.message_trails()),
        "session:queueSnapshot" => Answer::Now(sessions.queue_snapshot().map(|queue| json!(queue))),
        "session:suspend" => {
            Answer::later(
                async move { Ok(json!(sessions.suspend(&id, project_id.as_deref()).await?)) },
            )
        }
        "session:resume" => {
            let prompt = typed(second);
            Answer::later(async move {
                let resumed = sessions.resume(&id, prompt, project_id.as_deref());
                Ok(json!(resumed.await?))
            })
        }
        "session:resumeOnOpen" => Answer::later(async move {
            Ok(json!(
                sessions.resume_on_open(&id, project_id.as_deref()).await?
            ))
        }),
        "session:reset" => {
            Answer::later(
                async move { Ok(json!(sessions.reset(&id, project_id.as_deref()).await?)) },
            )
        }
        "task:resolvePr" => Answer::later(async move {
            let resolved = sessions.resolve_pull_request(Some(sender), &id, project_id.as_deref());
            Ok(json!(resolved.await?))
        }),
        "pty:portRequest" => {
            sessions.connect_page(page);
            Answer::Nothing
        }
        "session:setFocused" => {
            let ids: Vec<String> = values.get(0);
            sessions.set_focused(&ids, page);
            Answer::Nothing
        }
        "session:setMounted" => {
            let ids: Vec<String> = values.get(0);
            sessions.set_mounted(&ids, page);
            Answer::Nothing
        }
        other => panic!("nothing listens to {other}"),
    }
}

/// The trail facts of an agent that may not have said which conversation it has.
fn facts(facts: &SessionFacts) -> Value {
    json!({
        "sessionType": facts.session_type,
        "agentSessionId": facts.agent_session_id,
        "cwd": facts.cwd,
        "cliTarget": facts.cli_target,
        "transcriptPath": facts.transcript_path,
    })
}

/// The project a page names, which each message has at the end.
fn named_project(channel: &str, values: &Values<'_>) -> Option<String> {
    match channel {
        "session:resume" => values.get(2),
        "session:spawn"
        | "session:reconcile"
        | "session:suspend"
        | "session:resumeOnOpen"
        | "session:reset"
        | "task:resolvePr" => values.get(1),
        _ => None,
    }
}

#[derive(Deserialize)]
struct Page {
    id: u32,
    #[serde(default)]
    gone: bool,
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let list: Vec<Value> = (0..6).map(|index| values.get(index)).collect();
    let outside = &app.outside;
    match method {
        "send" => {
            outside.pages.borrow_mut().insert(1);
            send(app, 1, false, &values.text(0), &Values::of(&list[1..]))
        }
        "from" => {
            let page: Page = values.get(0);
            let mut pages = outside.pages.borrow_mut();
            if page.gone {
                pages.remove(&u64::from(page.id));
            } else {
                pages.insert(u64::from(page.id));
            }
            drop(pages);
            send(
                app,
                page.id,
                page.gone,
                &values.text(1),
                &Values::of(&list[2..]),
            )
        }
        "leave" => {
            app.sessions.page_left(values.get(0));
            Answer::Nothing
        }
        "tell" => {
            app.events
                .emit(&told(&values.text(0), &Values::of(&list[1..])));
            Answer::Nothing
        }
        "refused" => {
            app.events.emit(&ManagerEvent::AgentStartRefused {
                session_id: values.get(0),
                session: values.get(1),
                refused: Rc::new(StartRefusal::CommandTooLong.into()),
            });
            Answer::Nothing
        }
        "own-call-reason" => {
            let (state, reason) = (values.get(1), values.get(2));
            now(mark_own_call_idle(
                &**outside,
                &values.text(0),
                state,
                reason,
            ))
        }
        "trail-facts" => {
            let found = app.sessions.trail_facts(&values.text(0), &values.text(1));
            now(found.as_ref().map(facts))
        }
        "read-trail" => {
            let known: Value = values.get(0);
            let asked = ReadFacts {
                session_type: typed(known["sessionType"].clone()),
                agent_session_id: typed(known["agentSessionId"].clone()),
                cwd: typed(known["cwd"].clone()),
                cli_target: typed(known["cliTarget"].clone()),
                transcript_path: typed(known["transcriptPath"].clone()),
            };
            let (retrieval, cursor) = (FakeIndex::named(&outside.fake, "worker"), values.get(1));
            let targets = collect_remote_targets(&*outside.fake);
            Answer::later(async move {
                Ok(json!(
                    read_trail(&*retrieval, targets, asked, cursor).await?
                ))
            })
        }
        "trail-changed" => {
            let trail: Vec<AssistantMessageTrailEntry> = values.get(1);
            app.sessions
                .trail_changed(&values.text(0), &trail, &values.text(2));
            Answer::Nothing
        }
        "resume" => {
            let task_id = values.text(0);
            let controller = AbortController::new();
            let resume = outside.register(&task_id, &controller);
            app.others
                .borrow_mut()
                .insert(task_id, (controller, resume));
            Answer::Nothing
        }
        "resume-over" => {
            let ended = app.others.borrow_mut().remove(&values.text(0));
            drop(ended);
            Answer::Nothing
        }
        "was-stopped" => {
            let others = app.others.borrow();
            now(others[&values.text(0)].0.signal().is_aborted())
        }
        "stop-resumes" => {
            outside.abort(&values.text(0));
            Answer::Nothing
        }
        "rows" => now(outside.rows(&values.text(0), &values.text(1))),
        "execute" => {
            outside.execute(&values.text(0), &values.text(1));
            Answer::Nothing
        }
        "close-database" => {
            outside.close(&values.text(0));
            Answer::Nothing
        }
        "now" => {
            outside.now_answers(&values.text(0), values.get(1));
            Answer::Nothing
        }
        "close-window" => {
            outside.window_gone.set(true);
            Answer::Nothing
        }
        other => panic!("the recordings have no {other}"),
    }
}

#[test]
fn answers_the_messages_about_one_session_or_task() {
    replay("session-messages", app, call);
}

#[test]
fn gives_each_page_its_connection_until_it_goes() {
    replay("session-ports", app, call);
}

#[test]
fn tells_the_windows_at_once_or_a_little_later() {
    replay("session-pushes", app, call);
}

#[test]
fn shows_the_line_of_agents_when_it_changed() {
    replay("session-queue", app, call);
}

#[test]
fn counts_a_start_and_writes_it_down() {
    replay("session-starts", app, call);
}

#[test]
fn pauses_an_agent_that_idled_too_long() {
    replay("session-idles", app, call);
}

#[test]
fn pauses_no_agent_that_waits_at_its_usage_limit() {
    replay("newer/session-idles-at-limit", app, call);
}

#[test]
fn tries_a_failed_launch_once_more() {
    replay("session-retries", app, call);
}

#[test]
fn says_why_an_agent_did_not_start() {
    replay("session-reasons", app, call);
}

#[test]
fn pauses_a_task_whose_start_was_refused() {
    replay("session-refusals", app, call);
}

#[test]
fn starts_anew_after_an_agent_that_never_ran() {
    replay("session-unseen", app, call);
}

#[test]
fn ends_a_session_and_its_row() {
    replay("session-exits", app, call);
}

#[test]
fn links_what_the_output_says_of_a_pull_request() {
    replay("session-pull-requests", app, call);
}

#[test]
fn moves_a_task_whose_plan_was_approved() {
    replay("session-plans", app, call);
}

/// An agent that could not be paused goes on using its place, so the log has to say it.
#[test]
fn a_pause_of_an_idle_session_of_no_project_that_fails_is_logged() {
    let bench = Bench::new();
    let world = json!({ "answers": { "suspend": { "$throws": "the host is gone" } } });
    let app = app(&bench, typed(world));
    let log = Log::listen();

    app.events.emit(&ManagerEvent::IdleTimeout {
        session_id: "s".to_owned(),
        task_id: "t".to_owned(),
        minutes: 5.0,
    });
    bench.settle();

    log.assert_says(
        &["WARN", "[idle-timeout] suspend failed: the host is gone"],
        &[],
    );
}

/// The session may have left the app by the time its start is heard: of no project, and of one. It still counts as
/// a start, with nothing said of a worktree, and nothing is reported.
#[test]
fn a_session_that_left_before_its_start_is_heard_counts_without_a_worktree() {
    let gone = json!({ "agent-name": "claude" });
    let of_a_project = json!({ "agent-name": "claude", "project-of": "p" });
    for answers in [gone, of_a_project] {
        let bench = Bench::new();
        let world = json!({ "projects": [{ "id": "p", "path": "/p" }], "sql": { "p": [] }, "answers": answers });
        let app = app(&bench, typed(world));
        let session = json!({
            "id": "s", "taskId": "t", "projectId": "p", "pid": null, "status": "running", "shell": "bash",
            "cwd": "/p", "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null,
        });

        app.events.emit(&told(
            "session-changed",
            &Values::of(&[json!("s"), session]),
        ));
        bench.settle();

        let events: Vec<String> = bench.events().iter().map(ToString::to_string).collect();
        let events = events.join("\n");
        assert!(events.contains("session_spawn"), "{events}");
        assert!(!events.contains("worktree"), "{events}");
        assert!(!events.contains("session_db_write"), "{events}");
    }
}

/// The card would stay in the planning column with nobody told why.
#[test]
fn a_plan_exit_whose_columns_cannot_be_read_is_reported() {
    let bench = Bench::new();
    let task = "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id, session_id)
        VALUES ('t', 'Fix it', '00000000-0000-4000-8000-000000000002', 0, 't', 't', 1, 's')";
    let session = json!({
        "id": "s", "taskId": "t", "projectId": "p", "pid": null, "status": "running", "shell": "bash",
        "cwd": "/p", "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null,
    });
    let world = json!({
        "projects": [{ "id": "p", "path": "/p" }],
        "sql": { "p": [task, "ALTER TABLE swimlanes RENAME TO gone"] },
        "answers": { "sessions": [session] },
    });
    let app = app(&bench, typed(world));

    app.events.emit(&ManagerEvent::PlanExit {
        session_id: "s".to_owned(),
    });
    bench.settle();

    let events: Vec<String> = bench.events().iter().map(ToString::to_string).collect();
    let events = events.join("\n");
    assert!(events.contains("plan_exit_move"), "{events}");
    assert!(events.contains("no such table"), "{events}");
}

/// The recorder leaves `registerArtifactDetection` out, which has recordings in `kangentic-artifacts`.
#[test]
fn hands_published_links_and_ended_turns_to_the_artifacts() {
    let bench = Bench::new();
    let app = app(&bench, typed(json!({})));
    app.events.emit(&ManagerEvent::ArtifactLinks {
        session_id: "s".to_owned(),
        urls: vec!["https://example.com/a".to_owned()],
        title: Some("A page".to_owned()),
    });
    app.events
        .emit(&ManagerEvent::TurnEnded(Box::new(TurnEnded {
            session_id: "s".to_owned(),
            task_id: "t".to_owned(),
            project_id: "p".to_owned(),
            agent_session_id: None,
            isolated_swimlane_id: None,
            turn_started_at: None,
            work_serial: 1,
            transcript_anchor: None,
            held_reported: false,
        })));
    bench.settle();
    let told = [
        json!(["artifact-links", "s", ["https://example.com/a"], "A page"]),
        json!(["turn-ended", "s", "t", "p"]),
    ];
    assert_eq!(bench.events(), told);
}
