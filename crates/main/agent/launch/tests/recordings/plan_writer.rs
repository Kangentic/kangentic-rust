//! The file each plan hook reads, kept up to date. The cases of the original's `plan-approval-writer.test.ts`,
//! `plan-approval-writer-fallbacks.test.ts` and `plan-approval-writer-missing-folder.test.ts`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_launch::plan_approval::*;
use kangentic_shared_types::{
    BoardProfile, PermissionMode, PlanApproval, Project, Session, Swimlane, Task, Workflow,
    WorkflowDraft, WorkflowStepPlan,
};
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::fake_disk::FakeDisk;
use crate::outside::logged;
use crate::plans::{Boards, Failure, planning, workflow};

/// The app as the writer sees it: one board, whose tasks have a plan column that goes on to `work`.
struct App {
    boards: Mutex<Boards>,
    disk: Arc<FakeDisk>,
    /// The sessions whose agent can have its plan approved.
    able: Mutex<HashSet<String>>,
    open_read: Mutex<Option<OpenRead>>,
    writes_fail: AtomicBool,
    /// The file of each write that was tried.
    writes: Mutex<Vec<String>>,
    /// The boards whose workflows were told.
    told: Mutex<Vec<String>>,
    /// Runs in the middle of the next write.
    during_write: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl App {
    fn boards(&self) -> MutexGuard<'_, Boards> {
        self.boards.lock().unwrap()
    }
}

impl PlanBoards for App {
    fn project(&self, project_id: &str) -> Option<Project> {
        self.boards().project(project_id)
    }

    fn task_profile(
        &self,
        task_id: &str,
        id: Option<&str>,
        path: Option<&str>,
    ) -> Option<BoardProfile> {
        self.boards().task_profile(task_id, id, path)
    }

    fn with_profile(
        &self,
        column: &Swimlane,
        profile: Option<&BoardProfile>,
        columns: &[Swimlane],
    ) -> Swimlane {
        self.boards().with_profile(column, profile, columns)
    }

    fn target_agent(&self, choice: AgentChoice<'_>) -> String {
        self.boards().target_agent(choice)
    }

    fn agent_plans(&self, agent: &str) -> Option<WorkflowStepPlan> {
        self.boards().agent_plans(agent)
    }
}

impl WorkflowStore for App {
    type Failure = Failure;

    fn is_database_failure(failure: &Failure) -> bool {
        Boards::is_database_failure(failure)
    }

    fn has_database(&self, project_id: &str) -> Result<bool, Failure> {
        self.boards().has_database(project_id)
    }

    fn columns(&self, project_id: &str) -> Vec<Swimlane> {
        self.boards().columns(project_id)
    }

    fn workflow(&self, home: &str, workflow_id: &str) -> Result<Option<Workflow>, Failure> {
        self.boards().workflow(home, workflow_id)
    }

    fn workflow_tasks(&self, home: &str, workflow_id: &str) -> Result<WorkflowTasks, Failure> {
        self.boards().workflow_tasks(home, workflow_id)
    }

    fn write_adopted_draft(
        &self,
        home: &str,
        id: &str,
        draft: &WorkflowDraft,
    ) -> Result<bool, Failure> {
        self.boards().write_adopted_draft(home, id, draft)
    }

    fn clear_legacy_plan_approval(&self, home: &str, workflow_id: &str) -> Result<(), Failure> {
        self.boards().clear_legacy_plan_approval(home, workflow_id)
    }

    fn set_task_plan_approval(
        &self,
        project_id: &str,
        task_id: &str,
        approval: &StoredApproval,
    ) -> Result<(), Failure> {
        self.boards()
            .set_task_plan_approval(project_id, task_id, approval)
    }

    fn report_adoption(&self, failure: &Failure) {
        self.boards().report_adoption(failure);
    }
}

impl DecisionHost for App {
    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, Failure> {
        self.boards().task(project_id, task_id)
    }

    fn project_columns(&self, project_id: &str) -> Result<Vec<Swimlane>, Failure> {
        self.boards().project_columns(project_id)
    }

    fn workflow_of_task(&self, task: &Task, project_id: &str) -> Result<Option<Workflow>, Failure> {
        self.boards().workflow_of_task(task, project_id)
    }

    fn board_waits(
        &self,
        id: &str,
        columns: &[Swimlane],
        task: &Task,
    ) -> Result<HashSet<String>, Failure> {
        self.boards().board_waits(id, columns, task)
    }

    fn plan_exit_target(
        &self,
        task: &Task,
        columns: &[Swimlane],
        path: Option<&str>,
    ) -> Option<Swimlane> {
        self.boards().plan_exit_target(task, columns, path)
    }

    fn global_permission_mode(&self, project_path: Option<&str>) -> StoredMode {
        self.boards().global_permission_mode(project_path)
    }

    fn effective_mode(&self) -> ResolveEffectiveMode {
        self.boards().effective_mode()
    }
}

impl WorkflowNotices for App {
    type Failure = Failure;

    fn memberships(&self, project_id: &str) -> Result<Vec<WorkflowMembership>, Failure> {
        self.told.lock().unwrap().push(project_id.to_owned());
        Ok(Vec::new())
    }

    fn project_ids(&self) -> Result<Vec<String>, Failure> {
        Ok(Vec::new())
    }

    fn open_workflows(&self, _project_id: &str) -> Result<Vec<Workflow>, Failure> {
        Ok(Vec::new())
    }

    fn notify_changed(&self, _home_project_id: &str, _workflow_id: &str) {}
}

impl PlanApprovalHost for App {
    fn agent_can_approve(&self, session_id: &str) -> bool {
        self.able.lock().unwrap().contains(session_id)
    }

    fn open_read_blocking_rename(&self, _path: &str) -> Option<OpenRead> {
        self.open_read.lock().unwrap().take()
    }

    fn write_decision(&self, path: &str, decision: &PlanApprovalDecision) -> bool {
        self.writes.lock().unwrap().push(path.to_owned());
        let during_write = self.during_write.lock().unwrap().take();
        if let Some(during_write) = during_write {
            during_write();
        }
        let text = serde_json::to_string(decision).unwrap();
        !self.writes_fail.load(Ordering::Relaxed) && self.disk.write(path, text.as_bytes()).is_ok()
    }
}

struct Running {
    app: Arc<App>,
    disk: Arc<FakeDisk>,
    spawns: Arc<PlanApprovalSpawns>,
    writer: Arc<PlanApprovalWriter<App>>,
}

fn folder(session_id: &str) -> String {
    format!("/mock/home/.kangentic/sessions/{session_id}")
}

fn session(session_id: &str, status: &str) -> Session {
    let session = json!({
        "id": session_id, "taskId": "api", "projectId": "home", "pid": null, "status": status, "shell": "", "cwd": "",
        "startedAt": "2026-08-01T00:00:00.000Z", "exitCode": null, "resuming": false, "transient": false, "agentSessionId": null,
    });
    serde_json::from_value(session).unwrap()
}

/// A writer that knows no session yet, on a disk without the folder of one.
fn without_folders() -> Running {
    let disk = Arc::new(FakeDisk::default());
    let app = Arc::new(App {
        boards: Mutex::new(planning()),
        disk: Arc::clone(&disk),
        able: Mutex::new(HashSet::from(["s1".to_owned(), "s2".to_owned()])),
        open_read: Mutex::default(),
        writes_fail: AtomicBool::new(false),
        writes: Mutex::default(),
        told: Mutex::default(),
        during_write: Mutex::default(),
    });
    let spawns = Arc::new(PlanApprovalSpawns::new());
    let writer = PlanApprovalWriter::start(
        Arc::clone(&app),
        disk.clone(),
        Arc::clone(&spawns),
        Platform::Linux,
    );
    Running {
        app,
        disk,
        spawns,
        writer,
    }
}

/// The start of a session makes its folder. The writer never does.
fn running() -> Running {
    let running = without_folders();
    running.disk.put_folder(&folder("s1"));
    running.disk.put_folder(&folder("s2"));
    running
}

const APPROVING: &str = r#"{"approve":true,"mode":"acceptEdits","detail":"Moved to Column work"}"#;
const DECLINING: &str = r#"{"approve":false,"mode":"acceptEdits","detail":"Moved to Column work"}"#;
const NO_APPROVAL: &str = r#"{"approve":false,"mode":"default","detail":null}"#;

impl Running {
    fn note(&self, session_id: &str) {
        self.writer.note_session(&session(session_id, "running"));
    }

    fn file(&self, session_id: &str) -> Option<String> {
        self.disk
            .files()
            .remove(&format!("{}/plan-approval.json", folder(session_id)))
    }

    fn assert_file(&self, session_id: &str, expected: Option<&str>) {
        assert_eq!(self.file(session_id).as_deref(), expected);
        let approves = expected.is_some_and(|text| text.starts_with(r#"{"approve":true"#));
        assert_eq!(self.writer.approves(session_id), approves);
    }

    fn set_approval(&self, approval: PlanApproval) {
        self.app.boards().columns[1].plan_approval = approval.into();
    }

    fn set_mode(&self, mode: PermissionMode) {
        self.app.boards().columns[2].permission_mode = Some(mode.into());
    }

    fn set_able(&self, session_id: &str, is_able: bool) {
        let mut able = self.app.able.lock().unwrap();
        if is_able {
            able.insert(session_id.to_owned());
        } else {
            able.remove(session_id);
        }
    }

    fn fail_writes(&self, fail: bool) {
        self.app.writes_fail.store(fail, Ordering::Relaxed);
    }

    /// How often a write to the file of this session was tried.
    fn writes(&self, session_id: &str) -> usize {
        let path = format!("{}/plan-approval.json", folder(session_id));
        let writes = self.app.writes.lock().unwrap();
        writes.iter().filter(|written| **written == path).count()
    }

    fn reads(&self) -> usize {
        self.app.boards().count("columns")
    }

    fn told(&self) -> Vec<String> {
        self.app.told.lock().unwrap().clone()
    }

    /// A task changed on the board, and the pass after it is over.
    async fn change_board(&self) {
        self.writer.schedule_refresh(None);
        sleep(PASS).await;
    }
}

/// Longer than the 100 ms changes are collected.
const PASS: Duration = Duration::from_millis(110);
/// Longer than a retry, which is a pass one second later.
const RETRY: Duration = Duration::from_millis(1_110);
const LONG: Duration = Duration::from_secs(60);
/// The first write and three more.
const EVERY_TRY: usize = 4;

#[tokio::test(start_paused = true)]
async fn writes_the_decision_of_a_new_session() {
    let running = running();
    running.note("s1");
    running.assert_file("s1", Some(APPROVING));
    assert!(!running.writer.approves("unknown"));

    // It says so again and nothing changed.
    running.set_approval(PlanApproval::Manual);
    running.note("s1");
    assert_eq!((running.reads(), running.writes("s1")), (1, 1));

    let mut terminal = session("s2", "running");
    terminal.transient = Some(true);
    running.writer.note_session(&terminal);
    running.assert_file("s2", None);
}

#[tokio::test(start_paused = true)]
async fn writes_where_the_start_of_the_session_said() {
    let running = running();
    running.disk.put_folder("/elsewhere/s1");
    running.set_mode(PermissionMode::BypassPermissions);
    let spawned = SpawnedSession {
        session_dir: "/elsewhere/s1".to_owned(),
        bypass_available: true,
    };
    running.spawns.note("s1", spawned);
    running.note("s1");
    let files = running.disk.files();
    let bypass = r#"{"approve":true,"mode":"bypassPermissions","detail":"Moved to Column work"}"#;
    assert_eq!(files["/elsewhere/s1/plan-approval.json"], bypass);
    // Without a note of its start a session has no way into that mode.
    running.note("s2");
    assert!(!running.file("s2").unwrap().contains("bypassPermissions"));
}

#[tokio::test(start_paused = true)]
async fn writes_again_when_the_board_changes() {
    let running = running();
    running.note("s1");
    running.set_approval(PlanApproval::Manual);
    for _ in 0..3 {
        running.writer.schedule_refresh(Some("home"));
    }
    running.writer.schedule_refresh(Some("mobile"));
    running.writer.schedule_refresh(Some(""));
    sleep(Duration::from_millis(90)).await;
    running.assert_file("s1", Some(APPROVING));
    assert!(running.told().is_empty());
    sleep(Duration::from_millis(20)).await;
    running.assert_file("s1", Some(DECLINING));
    assert_eq!(running.told(), ["home", "mobile"]);
    sleep(LONG).await;
    assert_eq!(running.told().len(), 2);
    assert_eq!((running.reads(), running.writes("s1")), (2, 2));

    // A pass that finds the same decision writes nothing, and a change of a task tells no workflow.
    running.change_board().await;
    assert_eq!((running.reads(), running.writes("s1")), (3, 2));
    assert_eq!(running.told().len(), 2);

    running.set_mode(PermissionMode::Auto);
    running.change_board().await;
    assert_eq!(running.writes("s1"), 3);
}

/// The pick of a task in a workflow is changed while its agent is planning.
#[tokio::test(start_paused = true)]
async fn follows_a_new_pick_of_a_workflow_task_while_its_agent_plans() {
    let running = running();
    let pick = |approval: PlanApproval| {
        running.app.boards().tasks.get_mut()[0].1.plan_approval = Some(approval.into());
    };
    let started = workflow("running", None, Value::Null);
    running.app.boards().workflow = RefCell::new(Some(started));
    pick(PlanApproval::Automatic);
    running.note("s1");
    running.assert_file("s1", Some(APPROVING));
    pick(PlanApproval::Manual);
    running.change_board().await;
    running.assert_file("s1", Some(DECLINING));
    pick(PlanApproval::Automatic);
    running.change_board().await;
    running.assert_file("s1", Some(APPROVING));
}

/// A pass reads the board once for all its sessions. One that is written beside it has read a newer board.
#[tokio::test(start_paused = true)]
async fn never_writes_an_older_decision_over_a_newer_one() {
    let running = Arc::new(running());
    running.set_able("s2", false);
    running.note("s1");
    running.note("s2");
    running.set_mode(PermissionMode::Auto);
    let (send_beside, beside) = std::sync::mpsc::channel();
    let app = Arc::clone(&running);
    *running.app.during_write.lock().unwrap() = Some(Box::new(move || {
        app.set_approval(PlanApproval::Manual);
        app.set_able("s2", true);
        let (written, is_written) = std::sync::mpsc::channel();
        let app = Arc::clone(&app);
        send_beside
            .send(std::thread::spawn(move || {
                app.note("s2");
                let _ = written.send(());
            }))
            .unwrap();
        // Time enough for a write that does not wait for the pass. One that waits comes after it.
        let _ = is_written.recv_timeout(Duration::from_millis(300));
    }));
    running.change_board().await;
    beside.recv().unwrap().join().unwrap();
    let declining = DECLINING.replace("acceptEdits", "auto");
    running.assert_file("s2", Some(&declining));
}

#[tokio::test(start_paused = true)]
async fn asks_again_what_the_agent_can_do() {
    let running = running();
    running.set_able("s1", false);
    running.writer.note_session(&session("s1", "queued"));
    running.assert_file("s1", Some(DECLINING));
    running.set_able("s1", true);
    running.note("s1");
    running.assert_file("s1", Some(APPROVING));
    assert_eq!(running.reads(), 2);
}

#[tokio::test(start_paused = true)]
async fn lets_go_of_a_session_that_ends() {
    for ends in ["suspended", "exited", "forgotten"] {
        let running = running();
        running.note("s1");
        let spawned = SpawnedSession {
            session_dir: folder("s1"),
            bypass_available: false,
        };
        running.spawns.note("s1", spawned);
        if ends == "forgotten" {
            running.writer.forget_session("s1");
            assert_eq!(running.spawns.get("s1"), None);
        } else {
            running.writer.note_session(&session("s1", ends));
            assert!(running.spawns.get("s1").is_some());
        }
        assert!(!running.writer.approves("s1"));
        running.change_board().await;
        assert_eq!(running.reads(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn tells_a_start_the_mode_after_the_plan() {
    let running = running();
    running.set_mode(PermissionMode::BypassPermissions);
    // The user may turn the automations on again while the session runs.
    running.app.boards().tasks.get_mut()[0]
        .1
        .automations_disabled = true;
    let mode = || running.spawns.mode_after_plan("home", "api");
    assert_eq!(mode(), Some(PermissionMode::BypassPermissions.into()));
    running.set_approval(PlanApproval::Manual);
    assert_eq!(mode(), None);
    running.set_approval(PlanApproval::Automatic);
    assert!(mode().is_some());
    running.writer.dispose();
    assert_eq!(mode(), None);
}

#[tokio::test(start_paused = true)]
async fn does_nothing_once_it_has_ended() {
    let running = running();
    running.note("s1");
    running.writer.schedule_refresh(Some("home"));
    running.writer.dispose();
    running.writer.schedule_refresh(Some("home"));
    running.note("s2");
    sleep(LONG).await;
    assert!(running.told().is_empty());
    assert_eq!(running.reads(), 1);
    assert!(!running.writer.approves("s1"));
    running.assert_file("s2", None);
}

#[tokio::test(start_paused = true)]
async fn approves_nothing_from_a_board_it_cannot_read() {
    let running = running();
    running.app.boards().unread.insert("home");
    let ((), lines) = logged(|| running.note("s1"));
    assert_eq!(
        lines,
        ["[plan-approval] Could not read the decision for session s1: Locked"]
    );
    running.assert_file("s1", Some(NO_APPROVAL));
    running.change_board().await;
    assert_eq!(running.writes("s1"), 1);
    running.app.boards().unread.clear();
    running.change_board().await;
    running.assert_file("s1", Some(APPROVING));
}

#[tokio::test(start_paused = true)]
async fn tries_a_write_that_failed_again() {
    let running = running();
    running.fail_writes(true);
    running.note("s1");
    running.assert_file("s1", None);
    sleep(Duration::from_millis(1_090)).await;
    assert_eq!(running.writes("s1"), 1);
    running.fail_writes(false);
    sleep(Duration::from_millis(20)).await;
    running.assert_file("s1", Some(APPROVING));
    sleep(LONG).await;
    assert_eq!(running.writes("s1"), 2);
}

#[tokio::test(start_paused = true)]
async fn gives_up_after_three_more_writes() {
    let running = running();
    running.fail_writes(true);
    running.note("s1");
    sleep(LONG).await;
    assert_eq!(running.writes("s1"), EVERY_TRY);

    // Each change starts over: of the board, a new session, and what an agent can do.
    running.writer.schedule_refresh(None);
    sleep(LONG).await;
    assert_eq!(running.writes("s1"), 2 * EVERY_TRY);
    running.note("s2");
    assert_eq!(running.writes("s2"), 1);
    sleep(LONG).await;
    assert_eq!(running.writes("s2"), EVERY_TRY);
    running.set_able("s2", false);
    running.note("s2");
    sleep(LONG).await;
    assert_eq!(running.writes("s2"), 2 * EVERY_TRY);
}

#[tokio::test(start_paused = true)]
async fn starts_over_after_a_write_that_worked() {
    let running = running();
    running.fail_writes(true);
    running.note("s1");
    sleep(RETRY).await;
    assert_eq!(running.writes("s1"), 2);
    running.fail_writes(false);
    sleep(RETRY).await;
    assert_eq!(running.writes("s1"), 3);
    running.fail_writes(true);
    running.set_mode(PermissionMode::Auto);
    running.change_board().await;
    sleep(LONG).await;
    assert_eq!(running.writes("s1"), 3 + EVERY_TRY);
}

/// Without a file the user decides. With the old one the hook would approve what the board no longer does.
#[tokio::test(start_paused = true)]
async fn removes_an_approval_it_cannot_replace() {
    let running = running();
    running.note("s1");
    running.fail_writes(true);
    running.set_approval(PlanApproval::Manual);
    running.change_board().await;
    running.assert_file("s1", None);
    running.fail_writes(false);
    sleep(RETRY).await;
    running.assert_file("s1", Some(DECLINING));
}

#[tokio::test(start_paused = true)]
async fn says_what_the_file_holds_when_it_can_neither_replace_nor_remove_it() {
    let running = running();
    running.note("s1");
    running.fail_writes(true);
    let path = format!("{}/plan-approval.json", folder("s1"));
    running.disk.fail("remove", &path, ErrorKind::ResourceBusy);
    running.set_approval(PlanApproval::Manual);
    running.change_board().await;
    running.assert_file("s1", Some(APPROVING));
    running.fail_writes(false);
    sleep(RETRY).await;
    running.assert_file("s1", Some(DECLINING));
}

#[tokio::test(start_paused = true)]
async fn keeps_any_other_answer_it_cannot_replace() {
    use PlanApproval::{Automatic, Manual};
    let cases = [
        (Automatic, Automatic, APPROVING),
        (Manual, Automatic, DECLINING),
        (Manual, Manual, DECLINING),
    ];
    for (previous, next, kept) in cases {
        let running = running();
        running.set_approval(previous);
        running.note("s1");
        running.fail_writes(true);
        running.set_approval(next);
        running.set_mode(PermissionMode::Auto);
        running.change_board().await;
        assert_eq!(running.writes("s1"), 2);
        running.assert_file("s1", Some(kept));
    }
}

#[tokio::test(start_paused = true)]
async fn waits_for_a_read_of_the_file() {
    let running = running();
    let (end, ended) = tokio::sync::oneshot::channel::<()>();
    let open_read: OpenRead = Box::pin(async {
        let _ = ended.await;
    });
    *running.app.open_read.lock().unwrap() = Some(open_read);
    running.note("s1");
    sleep(LONG).await;
    assert_eq!(running.writes("s1"), 0);
    running.assert_file("s1", None);
    // The write after it does not wait for another one.
    let never: OpenRead = Box::pin(std::future::pending());
    *running.app.open_read.lock().unwrap() = Some(never);
    end.send(()).unwrap();
    sleep(PASS).await;
    running.assert_file("s1", Some(APPROVING));
}

const NO_FOLDER: &str = "[plan-approval] Session s1 has no session folder (path from derived), so no decision was written";

#[tokio::test(start_paused = true)]
async fn makes_no_folder_for_a_session() {
    let running = without_folders();
    running.disk.put_folder("/mock/home");
    let ((), lines) = logged(|| running.note("s1"));
    assert_eq!(lines, [NO_FOLDER]);
    // One that arrives in time needs no change of the board.
    running.disk.put_folder(&folder("s1"));
    sleep(RETRY).await;
    running.assert_file("s1", Some(APPROVING));

    let spawned = SpawnedSession {
        session_dir: "/gone/s2".to_owned(),
        bypass_available: false,
    };
    running.spawns.note("s2", spawned);
    let ((), lines) = logged(|| running.note("s2"));
    assert_eq!(
        lines,
        [NO_FOLDER.replace("s1", "s2").replace("derived", "record")]
    );
    sleep(LONG).await;
    assert!(!running.disk.exists("/gone"));
    assert_eq!(running.app.writes.lock().unwrap().len(), 1);
    running.disk.put_folder("/gone/s2");
    running.change_board().await;
    assert!(running.writer.approves("s2"));
}

/// Without a folder of the project nothing says where the hook of a session looks.
#[tokio::test(start_paused = true)]
async fn writes_nothing_for_a_project_without_a_folder() {
    let running = running();
    running.app.boards().projects.get_mut("home").unwrap().path = String::new();
    running.note("s1");
    assert_eq!(running.writes("s1"), 0);
    running.assert_file("s1", None);
    // A start that noted the folder needs no project.
    let spawned = SpawnedSession {
        session_dir: folder("s2"),
        bypass_available: false,
    };
    running.spawns.note("s2", spawned);
    running.note("s2");
    assert_eq!(running.writes("s2"), 1);
}

#[tokio::test(start_paused = true)]
async fn leaves_a_session_that_ends_in_the_middle_of_a_pass() {
    let running = running();
    running.note("s1");
    running.note("s2");
    running.set_mode(PermissionMode::Auto);
    let writer = Arc::clone(&running.writer);
    *running.app.during_write.lock().unwrap() = Some(Box::new(move || {
        writer.forget_session("s2");
    }));
    running.change_board().await;
    assert_eq!((running.writes("s1"), running.writes("s2")), (2, 1));
    assert!(!running.writer.approves("s2"));
    assert_eq!(running.file("s2").as_deref(), Some(APPROVING));
}

/// A session whose agent can do something else is written at once, here where the log is heard.
#[tokio::test(start_paused = true)]
async fn logs_a_missing_folder_once_until_a_write_works() {
    let running = without_folders();
    let write = |is_able: bool| {
        running.set_able("s1", is_able);
        logged(|| running.note("s1")).1
    };
    assert_eq!(write(true), [NO_FOLDER]);
    assert!(write(false).is_empty());
    assert!(write(true).is_empty());
    running.disk.put_folder(&folder("s1"));
    assert!(write(false).is_empty());
    running.assert_file("s1", Some(DECLINING));
    running.disk.remove_tree(&folder("s1")).unwrap();
    assert_eq!(write(true), [NO_FOLDER]);
}

#[tokio::test(start_paused = true)]
async fn stops_approving_when_the_file_is_gone() {
    let running = running();
    running.note("s1");
    running.disk.remove_tree("/mock").unwrap();
    running.change_board().await;
    running.assert_file("s1", None);
    assert!(!running.disk.exists("/mock"));
    // The folder is made anew, without the file.
    running.disk.put_folder(&folder("s1"));
    running.change_board().await;
    running.assert_file("s1", Some(APPROVING));
    running
        .disk
        .remove(&format!("{}/plan-approval.json", folder("s1")));
    running.disk.put_folder(&folder("s1"));
    running.change_board().await;
    running.assert_file("s1", Some(APPROVING));
}

/// Any other failure is left for the write, which reports it.
#[tokio::test(start_paused = true)]
async fn tries_the_write_when_the_folder_cannot_be_asked_about() {
    let running = without_folders();
    running
        .disk
        .fail("stat", &folder("s1"), ErrorKind::PermissionDenied);
    let ((), lines) = logged(|| running.note("s1"));
    assert!(lines.is_empty());
    assert_eq!(running.writes("s1"), 1);
    assert!(!running.writer.approves("s1"));
    let not_a_folder = without_folders();
    not_a_folder
        .disk
        .fail("stat", &folder("s1"), ErrorKind::NotADirectory);
    let ((), lines) = logged(|| not_a_folder.note("s1"));
    assert_eq!(lines, [NO_FOLDER]);
    assert_eq!(not_a_folder.writes("s1"), 0);
}
