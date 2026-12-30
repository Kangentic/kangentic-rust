//! `fixtures/record/small.ts`

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::app::TaskWorktreeRead;
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::app::CallRecords;
use kangentic_automations::turn_end::{RecapKind, RecapTurns};
use kangentic_automations::{
    AutomationFailureNotices, AutomationRunOutcome, AutomationRunSummary, FailureWindow,
};
use kangentic_db_repositories::RecordBackgroundCallInput;
use kangentic_git_core::worktree_head::WorktreeWork;
use kangentic_protocol::events::event::BoardChange;
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_shared_types::{
    AppConfig, AutomationRunFailure, AutomationRunStatus, AutomationTrigger, BoardProfile,
    ConversationExpiredNotice, LeftoverProcessOutcome, LeftoverProcessPlace, McpConnectionCheck,
    Number, OrUnknown, SessionRecord, StopScriptFailedEvent, Task,
};
use kangentic_workflows::agent_app::Settings;
use serde::Deserialize;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay, sorted};
use super::cases;
use super::world::{FakeApp, World, project};
use crate::app::{Failure, OpenProject};
use crate::automation_agent_deps::automation_agent_config;
use crate::automation_failures::report_automation_failures;
use crate::background_call_sink::BackgroundCallSink;
use crate::default_base_branch::first_named;
use crate::hide_project::{HideProject, ProjectWork, PullRequestRefresh};
use crate::idle_pause_lift::{WorkflowHolds, is_liftable_idle_pause};
use crate::idle_restart::{SettingsRestart, restart_idle_keeping_recap};
use crate::mcp_connection_watch::{McpConnectionWatch, McpConnectionWatchParts, McpConnections};
use crate::node_errors::node_code;
use crate::paste_error_message::{PasteFailure, translate_paste_submit_error};
use crate::pending_conversation_expired::{
    PendingConversationExpired, keep_notices_for_live_tasks,
};
use crate::picker_start_folder::resolve_picker_start_folder;
use crate::project_list_changed::notify_project_list_changed;
use crate::project_repos::ProjectRepos;
use crate::reap_verdict::{is_left_in_worktree, reap_verdict_of};
use crate::recovery_report::{RecoveryPass, report_recovery_pass_failure};
use crate::session_captures::{PayloadRules, path_for_agent, session_capture_dir};
use crate::task_profile::{BoardProfileList, load_task_profile};
use crate::task_running_work::{WorktreeLook, read_task_running_work};
use crate::task_windows::{PopOutWindows, TaskBrowsers, TaskWindows};
use crate::task_write_announce::{
    ANNOUNCED_TASK_WRITE_CHANNELS, BoardEvents, SenderPage, TaskBoardChange, TaskWriteAnnouncer,
};
use crate::worktree_setup_error::WorktreeSetupError;
use kangentic_port_fixtures::Log;

impl ProjectWork for FakeApp {
    fn pause_workflows<'a>(&'a self, project_id: &'a str) -> LocalBoxFuture<'a, ()> {
        Box::pin(self.later("pause-workflows", json!([project_id])).map(drop))
    }

    fn end_workflow_agents<'a>(&'a self, project_id: &'a str) -> LocalBoxFuture<'a, ()> {
        Box::pin(
            self.later("end-workflow-agents", json!([project_id]))
                .map(drop),
        )
    }

    fn end_design_agents<'a>(
        &'a self,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        let ended = self.later("end-design-agents", json!([project_id]));
        Box::pin(async { ended.await.map(drop) })
    }

    fn pause_task<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        let paused = self.later("pause-task", json!([task_id, project_id, "system"]));
        Box::pin(async { paused.await.map(drop) })
    }

    fn stop_fetches(&self, project_id: &str) {
        self.tell("stop-fetches", json!([project_id]))
    }

    fn stop_retrieval(&self, project_id: &str) {
        self.tell("stop-retrieval", json!([project_id]))
    }

    fn reconcile_embed_worker(&self) {
        self.tell("reconcile-embed-worker", json!([self.id()]))
    }

    fn detach_board_config(&self) {
        self.tell("detach-board-config", json!([]))
    }

    fn forget_that_it_was_opened(&self, project_id: &str) {
        self.tell("forget-opened", json!([project_id]))
    }

    fn forget_command_terminal_restore(&self, project_id: &str) {
        self.tell("forget-terminal-restore", json!([project_id]))
    }
}

impl PullRequestRefresh for FakeApp {
    fn stop(&self, project_id: &str) {
        self.tell("stop-pull-requests", json!([project_id]))
    }
}

impl PopOutWindows for FakeApp {
    fn close_for_task(&self, project_id: &str, task_id: &str) -> Result<usize, Failure> {
        let closed = self.ask("close-pop-outs", json!([project_id, task_id]))?;
        Ok(serde_json::from_value::<Option<usize>>(closed)?.unwrap_or_default())
    }

    fn open_keys(&self) -> Vec<String> {
        self.quiet("pop-outs", "").unwrap_or_default()
    }

    fn has_browser(&self, project_id: &str, owner_key: &str) -> bool {
        self.tell::<Option<bool>>("has-pop-out", json!(["browser", project_id, owner_key]))
            .unwrap_or_default()
    }

    fn close_browser(&self, project_id: &str, owner_key: &str) -> Result<(), Failure> {
        self.ask("close-pop-out", json!(["browser", project_id, owner_key]))
            .map(drop)
    }
}

impl TaskBrowsers for FakeApp {
    fn forget_agent_control(&self, project_id: Option<&str>, task_id: &str) {
        self.tell("forget-agent-control", json!([project_id, task_id]))
    }

    fn destroy_lanes(&self, task_id: &str) -> usize {
        self.tell::<Option<usize>>("destroy-lanes", json!([task_id]))
            .unwrap_or_default()
    }

    fn forget_design_browser(&self, task_id: &str) -> usize {
        self.tell::<Option<usize>>("forget-design-browser", json!([task_id]))
            .unwrap_or_default()
    }
}

impl WorkflowHolds for FakeApp {
    fn is_workflow_paused(&self, task: &Task, project_id: &str) -> Result<bool, Failure> {
        Ok(self.ask("workflow-state", json!([task.id, project_id]))? == json!("paused"))
    }

    fn is_under_recovery(&self, task_id: &str) -> bool {
        self.tell::<Option<bool>>("under-recovery", json!([task_id]))
            .unwrap_or_default()
    }
}

impl McpConnections for FakeApp {
    fn is_enabled(&self) -> bool {
        self.quiet("mcp-enabled", "").unwrap_or(true)
    }

    fn check(
        &self,
        project_id: &str,
        distros: &[String],
    ) -> LocalBoxFuture<'static, Result<McpConnectionCheck, Failure>> {
        let checked = self.later("check-connection", json!([project_id, distros]));
        Box::pin(async { Ok(serde_json::from_value(checked.await?)?) })
    }

    fn notify(&self, error: &str) {
        self.tell("notify-connection", json!([error]))
    }

    fn is_defect_or_environment_failure(&self, _: &Failure) -> bool {
        self.quiet("is-defect", "").unwrap_or(true)
    }
}

impl BoardEvents for FakeApp {
    fn board_changed(&self, project_id: &str, change: &TaskBoardChange) -> Result<(), Failure> {
        let event =
            json!([{ "projectId": project_id, "change": change.change, "ids": change.ids }]);
        self.ask("board-changed", event).map(drop)
    }
}

impl FailureWindow for FakeApp {
    fn is_destroyed(&self) -> bool {
        crate::app::MainWindow::is_destroyed(self)
    }

    fn automation_run_failed(&self, failure: &AutomationRunFailure) {
        self.tell("send", json!(["automation:runFailed", failure]))
    }

    fn stop_script_failed(&self, _: &StopScriptFailedEvent) {
        unreachable!()
    }
}

impl Settings for FakeApp {
    fn effective(&self, project_path: &str) -> Rc<AppConfig> {
        self.tell::<()>("effective-config", json!([project_path]));
        let mut config = AppConfig::default();
        config.agent.cli_paths = self.quiet("cli-paths", "").unwrap_or_default();
        config.mcp_server.enabled = self.quiet("mcp-enabled", "").unwrap_or(true);
        Rc::new(config)
    }

    fn global(&self) -> Rc<AppConfig> {
        self.tell::<()>("global-config", json!([]));
        let mut config = AppConfig::default();
        config.agent.cli_paths = self.quiet("cli-paths", "").unwrap_or_default();
        config.knowledge_graph = self.quiet("knowledge-graph", "");
        Rc::new(config)
    }

    fn default_base_branch(&self, _: &str) -> String {
        unreachable!()
    }
}

struct Small {
    fake: Rc<FakeApp>,
    repos: ProjectRepos,
    calls: BackgroundCallSink,
    failures: AutomationFailureNotices,
    windows: TaskWindows,
    hiding: Rc<HideProject>,
    expired: Rc<PendingConversationExpired>,
    recaps: Rc<RecapTurns>,
    watch: Rc<McpConnectionWatch>,
    writes: TaskWriteAnnouncer,
}

fn app(bench: &Rc<Bench>, world: World) -> Small {
    let fake = FakeApp::new(bench, world);
    let repos = fake.repos();
    let windows = TaskWindows {
        pop_outs: fake.clone(),
        browsers: fake.clone(),
        reports: fake.clone(),
    };
    let expired = Rc::new(PendingConversationExpired::default());
    Small {
        calls: BackgroundCallSink {
            repos: repos.clone(),
            reports: fake.clone(),
        },
        failures: AutomationFailureNotices::new(bench.timers.clone()),
        hiding: Rc::new(HideProject {
            work: fake.clone(),
            pull_requests: fake.clone(),
            sessions: fake.clone(),
            open: fake.clone(),
            windows: windows.clone(),
            expired: expired.clone(),
            reports: fake.clone(),
        }),
        recaps: RecapTurns::new(bench.timers.clone()),
        watch: McpConnectionWatch::new(McpConnectionWatchParts {
            sessions: fake.clone(),
            connections: fake.clone(),
            background: bench.clone(),
            reports: fake.clone(),
        }),
        writes: TaskWriteAnnouncer {
            window: fake.clone(),
            board_events: fake.clone(),
            app: fake.clone(),
            reports: fake.clone(),
        },
        fake,
        repos,
        windows,
        expired,
    }
}

fn recovery_pass(name: &str) -> RecoveryPass {
    use RecoveryPass::{
        ActivateProject, AttachmentHeal, ColdOpen, DeferredBoardConfig, HostConnected, IssueTitles,
        PtyHostLoss, RemoteProjects, ResourceCleanup, SessionReconcile, SessionRecovery,
    };
    let passes = [
        ResourceCleanup,
        SessionRecovery,
        SessionReconcile,
        HostConnected,
        ColdOpen,
        DeferredBoardConfig,
        PtyHostLoss,
        ActivateProject,
        RemoteProjects,
        IssueTitles,
        AttachmentHeal,
    ];
    passes
        .into_iter()
        .find(|pass| pass.as_str() == name)
        .unwrap()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Failed {
    run_id: String,
    automation_id: String,
    name: String,
    r#type: String,
    column_name: String,
    detail: String,
}

#[derive(Deserialize)]
struct Page {
    id: u32,
    gone: Option<bool>,
}

#[derive(Deserialize)]
struct Change {
    change: BoardChange,
    ids: Vec<String>,
}

async fn restart(
    app: (Rc<FakeApp>, Rc<RecapTurns>),
    project_id: String,
    task_id: String,
) -> Restarted {
    let (fake, recaps) = app;
    let asked = json!([project_id, "/p", task_id, "restarting"]);
    let answer = fake.later("restart", asked).await?;
    let text = |name: &str| answer[name].as_str();
    if let Some(session) = text("session") {
        let change = format!("UPDATE tasks SET session_id = '{session}' WHERE id = '{task_id}'");
        fake.execute(&project_id, &change);
    }
    if let Some(session) = text("mark") {
        recaps.mark(session, RecapKind::Expired);
    }
    Ok(match text("reason") {
        Some(reason) => SettingsRestart::Declined(reason.to_owned()),
        None => SettingsRestart::Restarted,
    })
}
type Restarted = Result<SettingsRestart, Failure>;

fn call(app: &Small, method: &str, values: &Values<'_>) -> Answer {
    let fake = &app.fake;
    let optional = |index: usize| values.get::<Option<String>>(index);
    match method {
        "context" => {
            let context = app.repos.context(optional(0).as_deref());
            let context = context.map(
                |context| json!({ "projectId": context.project_id, "projectPath": context.project_path }),
            );
            return Answer::Now(context);
        }
        "repos" => {
            let columns = app
                .repos
                .of(optional(0).as_deref())
                .and_then(|repos| Ok(repos.swimlanes().list()?));
            return Answer::Now(columns.map(|columns| json!(columns.len())));
        }
        "call" => {
            let call = json!({
                "id": "call", "job": "task_title", "taskId": null, "swimlaneId": null, "agent": "claude", "requestedModel": null,
                "effort": null, "usage": null, "durationMs": 5, "outcome": "succeeded", "detail": null, "startedAt": "t",
            });
            let call = RecordBackgroundCallInput {
                id: "call".to_owned(),
                job: serde_json::from_value(call["job"].clone()).unwrap(),
                task_id: None,
                swimlane_id: None,
                agent: "claude".to_owned(),
                requested_model: None,
                effort: None,
                usage: None,
                duration_ms: Number::from(5_u32),
                outcome: serde_json::from_value(call["outcome"].clone()).unwrap(),
                detail: None,
                started_at: "t".to_owned(),
            };
            app.calls.record(&values.text(0), &call).unwrap();
        }
        "calls" => {
            let rows = fake.rows("p", "SELECT id, agent, duration_ms FROM background_calls");
            return Answer::Now(Ok(rows));
        }
        "agent-config" => drop(automation_agent_config(&**fake, optional(0).as_deref())),
        "base-branch" => {
            let path = values.text(0);
            let branch = first_named(fake.tell("board-branch", json!([path])), || {
                fake.tell::<()>("effective-config", json!([path]));
                fake.quiet("config-branch", "").unwrap()
            });
            return Answer::Now(Ok(json!(branch)));
        }
        "failures" => {
            let failed = values.get::<Vec<Failed>>(0).into_iter();
            let failed = failed.map(|failed| AutomationRunOutcome {
                run_id: failed.run_id,
                automation_id: failed.automation_id,
                name: failed.name,
                r#type: OrUnknown::from_text(&failed.r#type),
                column_name: failed.column_name,
                status: AutomationRunStatus::Failed,
                detail: failed.detail,
            });
            let summary = AutomationRunSummary {
                failures: failed.collect(),
                ..AutomationRunSummary::default()
            };
            let mut task = any_task();
            "t".clone_into(&mut task.id);
            "Task".clone_into(&mut task.title);
            let trigger: AutomationTrigger = values.get(2);
            let project = optional(1);
            report_automation_failures(
                &app.failures,
                Some(&**fake),
                &**fake,
                &summary,
                &task,
                project.as_deref(),
                trigger,
            );
        }
        "list-changed" => notify_project_list_changed(&**fake),
        "recovery" => {
            let error: Failure = values.text(1).into();
            report_recovery_pass_failure(&**fake, recovery_pass(&values.text(0)), &*error);
        }
        "hide" => {
            let hiding = app.hiding.clone();
            let hidden = project(&values.text(0), "/p");
            let tasks: Option<Vec<String>> = values.get(1);
            return Answer::later(async move {
                let tasks = || tasks.ok_or_else(|| "The board cannot be read".into());
                hiding.suspend(&hidden, tasks).await.map(|()| Value::Null)
            });
        }
        "take-out" => {
            app.hiding.take_out_of_app(&project(&values.text(0), "/p"));
            return Answer::Now(Ok(json!([OpenProject::id(&**fake), fake.path()])));
        }
        "close-windows" => app.windows.close(optional(0).as_deref(), &values.text(1)),
        "queue" => app.expired.queue(values.get(0)),
        "take" => return Answer::Now(Ok(json!(app.expired.take(&values.text(0))))),
        "keep-live" => {
            let notices: Vec<ConversationExpiredNotice> = values.get(0);
            let project = values.text(1);
            let kept = keep_notices_for_live_tasks(&**fake, &app.repos, Some(&project), notices);
            return Answer::Now(Ok(json!(kept)));
        }
        "liftable" => {
            let record: Option<SessionRecord> = values.get(1);
            let task: Task = values.get(0);
            let is_liftable = is_liftable_idle_pause(&**fake, &**fake, &task, "p", record.as_ref());
            return Answer::Now(Ok(json!(is_liftable)));
        }
        "recap" => {
            let kind = match values.text(1).as_str() {
                "return" => RecapKind::Return,
                _ => RecapKind::Expired,
            };
            app.recaps.mark(&values.text(0), kind);
        }
        "recap-kind" => {
            let kind = app.recaps.kind(&values.text(0)).map(|kind| match kind {
                RecapKind::Expired => "expired",
                RecapKind::Return => "return",
            });
            return Answer::Now(Ok(json!(kind)));
        }
        "restart-idle" => {
            let (project_id, task_id, from) = (values.text(0), values.text(1), optional(2));
            let (repos, recaps) = (app.repos.clone(), app.recaps.clone());
            let restarting = restart(
                (fake.clone(), recaps.clone()),
                project_id.clone(),
                task_id.clone(),
            );
            return Answer::later(async move {
                let restart = async move || restarting.await;
                let ended = restart_idle_keeping_recap(
                    &recaps,
                    &repos,
                    &project_id,
                    &task_id,
                    from.as_deref(),
                    restart,
                );
                Ok(match ended.await? {
                    SettingsRestart::Restarted => json!("restarted"),
                    SettingsRestart::Declined(reason) => json!(reason),
                })
            });
        }
        "first-output" => app.watch.first_output(&values.text(0)),
        "task-write" => {
            let page = values.get::<Option<Page>>(0).map(|page| SenderPage {
                id: page.id,
                is_destroyed: page.gone.unwrap_or_default(),
            });
            let change = values
                .get::<Option<Change>>(2)
                .map(|change| TaskBoardChange {
                    change: change.change,
                    ids: change.ids,
                });
            app.writes
                .task_write(page, optional(1).as_deref(), change.as_ref());
        }
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

/// The task of a recording that needs one and reads little of it.
fn any_task() -> Task {
    cases("running-work").remove(0).argument(0)
}

#[test]
fn replays_the_small_helpers() {
    let fixtures = [
        "projects",
        "automation-failures",
        "hidden-projects",
        "expired-notices",
        "idle-pause-lifts",
        "idle-restarts",
        "connection-watch",
        "task-writes",
    ];
    for fixture in fixtures {
        replay(fixture, app, call);
    }
}

/// The two checks of `browser-payload.ts`, which is another task's.
pub(super) struct RecordedRules;

impl PayloadRules for RecordedRules {
    fn is_valid_session_id(&self, session_id: &str) -> bool {
        let lengths = session_id.split('-').map(str::len);
        lengths.eq([8, 4, 4, 4, 12])
            && session_id
                .chars()
                .all(|character| character == '-' || character.is_ascii_hexdigit())
    }

    fn is_cross_drive_path(&self, relative_path: &str) -> bool {
        relative_path.starts_with("\\\\") || relative_path.get(1..2) == Some(":")
    }
}

#[test]
fn names_the_captures_of_a_session() {
    for (system, platform) in [("windows", Platform::Windows), ("linux", Platform::Linux)] {
        for case in cases(&format!("capture-folder-{system}")) {
            let (project, session): (String, String) = (case.argument(0), case.argument(1));
            case.assert_result(&session_capture_dir(
                &RecordedRules,
                platform,
                &project,
                &session,
            ));
        }
        for case in cases(&format!("path-for-agent-{system}")) {
            let (folder, path): (String, String) = (case.argument(0), case.argument(1));
            case.assert_returns(&path_for_agent(&RecordedRules, platform, &folder, &path));
        }
    }
}

#[test]
fn opens_the_picker_in_a_folder_that_exists() {
    for (system, platform) in [("windows", Platform::Windows), ("linux", Platform::Linux)] {
        for case in cases(&format!("picker-start-{system}")) {
            let requested = case.raw_argument(0).and_then(Value::as_str);
            let there: Vec<String> = case.argument(2);
            let exists = |path: &str| there.iter().any(|known| known == path);
            let home: String = case.argument(1);
            case.assert_returns(&resolve_picker_start_folder(
                platform, requested, &home, exists,
            ));
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Left {
    task_id: String,
    outcome: LeftoverProcessOutcome,
    place: LeftoverProcessPlace,
}

#[test]
fn says_which_tasks_still_run_in_their_worktree() {
    for case in cases("left-in-worktree") {
        let left: Left = case.argument(0);
        case.assert_returns(&is_left_in_worktree(left.outcome, left.place));
    }
    for case in cases("reap-verdict") {
        let left = case.argument::<Vec<Left>>(0).into_iter();
        let entries: Vec<LeftoverEntry> = left
            .map(|left| LeftoverEntry {
                task_id: left.task_id,
                pid: 1,
                start_key: String::new(),
                label: String::new(),
                outcome: left.outcome,
                reason: None,
                because: None,
                place: left.place,
            })
            .collect();
        let tasks: BTreeSet<String> = reap_verdict_of(&entries)
            .tasks_left_running_in_worktree
            .into_iter()
            .collect();
        case.assert_returns(&tasks);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pasted {
    code: PasteFailure,
    message: String,
    held_reason: Option<Value>,
}

#[test]
fn words_a_failed_paste() {
    for case in cases("paste-errors") {
        let failed: Pasted = case.argument(0);
        let held_reason = failed.held_reason.as_ref().and_then(Value::as_str);
        let text = translate_paste_submit_error(failed.code, &failed.message, held_reason);
        case.assert_returns(&text);
    }
}

#[test]
fn words_a_worktree_that_was_not_made() {
    for case in cases("worktree-setup-errors") {
        let error = WorktreeSetupError::new(case.argument::<String>(0).into());
        assert_eq!(error.cause().to_string(), case.argument::<String>(0));
        case.assert_returns(&error.to_string());
    }
}

struct RecordedWorktree {
    files: Vec<String>,
    work: Option<WorktreeWork>,
    asked: RefCell<Vec<Value>>,
}

impl WorktreeLook for RecordedWorktree {
    fn exists(&self, path: &str) -> bool {
        let holds = |file: &String| Path::new(file).starts_with(path);
        self.files.iter().any(holds)
    }

    fn work<'a>(
        &'a self,
        worktree_path: &'a str,
        base_branch: &'a str,
    ) -> LocalBoxFuture<'a, Option<WorktreeWork>> {
        self.asked
            .borrow_mut()
            .push(json!([worktree_path, base_branch]));
        Box::pin(async { self.work.clone() })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Work {
    branch: Option<String>,
    commits_not_on_base: Option<u64>,
    uncommitted_files: usize,
}

#[test]
fn reads_what_a_reset_would_lose() {
    for case in cases("running-work") {
        let task: Task = case.argument(0);
        let work: Option<Work> = case.argument(1);
        let worktree = RecordedWorktree {
            files: case.argument(2),
            work: work.map(|work| WorktreeWork {
                branch: work.branch,
                commits_not_on_base: work.commits_not_on_base,
                uncommitted_files: work.uncommitted_files,
            }),
            asked: RefCell::default(),
        };
        let read = read_task_running_work(
            &worktree,
            &task,
            |_| "main".to_owned(),
            |_| case.argument(3),
        )
        .now_or_never()
        .unwrap();
        let read_worktree = read.worktree.map(|read| match read {
            TaskWorktreeRead::Unreadable => json!({ "readable": false }),
            TaskWorktreeRead::Read {
                branch,
                base_branch,
                commits_not_on_base,
                uncommitted_files,
            } => json!({
                "readable": true, "branch": branch, "baseBranch": base_branch,
                "commitsNotOnBase": commits_not_on_base, "uncommittedFiles": uncommitted_files,
            }),
        });
        let read = json!({ "liveAgent": read.live_agent, "worktree": read_worktree });
        case.assert_returns(&sorted(json!([read, worktree.asked.take()])));
    }
}

#[test]
fn announces_the_same_messages() {
    for case in cases("announced-writes") {
        case.assert_returns(&ANNOUNCED_TASK_WRITE_CHANNELS);
    }
}

/// `error.code` of an error that has none, such as one the app made itself.
#[test]
fn an_error_without_a_code_has_none() {
    assert_eq!(node_code(&Caught::named("Error", "x")), None);
}

struct BrokenBoardFile;

impl BoardProfileList for BrokenBoardFile {
    fn list(&self, _: Option<&str>) -> Result<Vec<BoardProfile>, Failure> {
        Err("The board's file is broken".into())
    }
}

/// A task runs without its profile when the board's file cannot be read, and the log says which task.
#[test]
fn profiles_that_cannot_be_read_are_logged_and_left_out() {
    let log = Log::listen();
    let loaded = load_task_profile(&BrokenBoardFile, "task-1234567890", Some("fast"), None);
    assert!(loaded.is_none());
    log.assert_says(
        &[
            "WARN",
            "Could not read Board Profiles for task task-123:",
            "The board's file is broken",
        ],
        &[],
    );
}

/// Work on another thread that fails for good fails its caller, who would otherwise wait for ever.
#[test]
#[should_panic(expected = "the work broke")]
fn a_panic_of_work_on_another_thread_reaches_the_caller() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async { crate::blocking::<()>(|| panic!("the work broke")).await });
}

/// `suspendProjectForHiding` of `hide-project.ts`: a task whose agent does not pause is written to the log with
/// the project it is in.
#[test]
fn a_task_that_does_not_pause_for_a_hidden_project_is_logged() {
    let log = Log::listen();
    let bench = Bench::new();
    let answers = json!({ "answers": { "pause-task": { "$throws": "the agent did not answer" } } });
    let small = app(&bench, serde_json::from_value(answers).unwrap());
    let hidden = project("p", "/p");
    let tasks = || Ok(vec!["task-1234567890".to_owned()]);
    let hiding = small.hiding.suspend(&hidden, tasks).now_or_never();
    assert!(matches!(hiding, Some(Ok(()))), "{hiding:?}");
    let said = format!(
        "[remote] could not suspend task task-123 of {}: the agent did not answer",
        hidden.name
    );
    log.assert_says(&[&said], &[]);
}
