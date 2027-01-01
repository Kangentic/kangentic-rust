//! A project to clean, with everything around it made up.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::error::Error;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};
use kangentic_agent_common::utility_process::off_main_exec::ExecError;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::outside;
use kangentic_db_repositories::{FailureLog, SoftAccess, WorkflowRepository};
use kangentic_git_core::GitError;
use kangentic_git_core::error::GitDirectoryMissingError;
use kangentic_git_worktrees::removal::project_ownership::set_aside::SetAsideKind;
use kangentic_mobile_bridge_relay::uploads::files::UploadFiles;
use kangentic_mobile_bridge_relay::uploads::sweep::{
    DeletingTree, SweepOutside, VerifiedOwnership,
};
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_shared_types::{
    LeftoverProcessOutcome, LeftoverProcessPlace, Session, Task, Workflow,
};
use kangentic_transition_engine::cleanup::cleanup_outside::{
    BranchLook, CleanupApp, CleanupGit, CleanupSessions, CleanupWorktrees, DoneRemovals, EndedTask,
    LateEntries, LeftRunning, LeftoverSweep, SessionEnds, TaskLock,
};
use kangentic_transition_engine::cleanup::resource_cleanup::{
    CleanupMemory, ResourceCleanup, Uploads,
};
use kangentic_transition_engine::project_rows::ProjectRows;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use serde_json::{Value, json};

use crate::harness::{Log, TestRows, TestThread, select};

pub const PROJECT: &str = "/repo";
/// The clock of a recording.
pub const NOW_MS: u64 = 1_798_016_887_654;

fn failure(message: &str) -> Caught {
    Caught::named("Error", message)
}

/// Files by path, and folders with the time of their last change in milliseconds. A folder that is only there
/// because of what is in it changed in 1970.
#[derive(Default)]
pub struct MemoryDisk {
    files: Mutex<BTreeMap<String, String>>,
    folders: Mutex<BTreeMap<String, u64>>,
    links: Mutex<HashSet<String>>,
    /// Folders whose times cannot be read.
    unreadable: Mutex<HashSet<String>>,
    /// Paths the system lets nobody ask about.
    forbidden: Mutex<HashSet<String>>,
}

impl MemoryDisk {
    pub fn add_files(&self, files: &BTreeMap<String, String>) {
        self.files.lock().unwrap().extend(files.clone());
    }

    pub fn add_folder(&self, path: &str, modified_ms: u64) {
        self.folders
            .lock()
            .unwrap()
            .insert(path.to_owned(), modified_ms);
    }

    /// Makes an old folder a link to one.
    pub fn link(&self, path: &str) {
        self.add_folder(path, 0);
        self.links.lock().unwrap().insert(path.to_owned());
    }

    pub fn refuse_stat(&self, path: &str) {
        self.unreadable.lock().unwrap().insert(path.to_owned());
    }

    /// `link_stat` and `real_path` of it fail as they do without the right to look.
    pub fn forbid(&self, path: &str) {
        self.forbidden.lock().unwrap().insert(path.to_owned());
    }

    fn check_allowed(&self, path: &str) -> io::Result<()> {
        if self.forbidden.lock().unwrap().contains(path) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }

    pub fn delete(&self, path: &str) {
        let inside = format!("{path}/");
        let is_left = |entry: &String| entry != path && !entry.starts_with(&inside);
        self.files.lock().unwrap().retain(|entry, _| is_left(entry));
        self.folders
            .lock()
            .unwrap()
            .retain(|entry, _| is_left(entry));
    }

    pub fn files(&self) -> BTreeMap<String, String> {
        self.files.lock().unwrap().clone()
    }

    pub fn holds(&self, path: &str) -> bool {
        self.kind_of(path).is_some()
    }

    fn below(&self, folder: &str) -> Vec<String> {
        let start = format!("{folder}/");
        let files: Vec<String> = self.files.lock().unwrap().keys().cloned().collect();
        let folders: Vec<String> = self.folders.lock().unwrap().keys().cloned().collect();
        let all = files.into_iter().chain(folders);
        all.filter_map(|path| path.strip_prefix(&start).map(str::to_owned))
            .collect()
    }

    fn kind_of(&self, path: &str) -> Option<EntryKind> {
        if self.files.lock().unwrap().contains_key(path) {
            return Some(EntryKind::File);
        }
        let is_folder =
            self.folders.lock().unwrap().contains_key(path) || !self.below(path).is_empty();
        is_folder.then_some(EntryKind::Directory)
    }
}

impl Files for MemoryDisk {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        if self.unreadable.lock().unwrap().contains(path) {
            return Err(ErrorKind::NotFound.into());
        }
        self.link_stat(path)
    }
    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        self.check_allowed(path)?;
        let modified_ms = self.folders.lock().unwrap().get(path).copied().unwrap_or(0);
        Ok(FileStat {
            kind: if self.links.lock().unwrap().contains(path) {
                EntryKind::Link
            } else {
                self.kind_of(path).ok_or(ErrorKind::NotFound)?
            },
            size: 0,
            modified_ns: i128::from(modified_ms) * 1_000_000,
            inode: 1,
            owner: None,
            mode: None,
        })
    }
    fn names_in(&self, folder: &str) -> io::Result<Vec<String>> {
        let mut names: Vec<String> = self
            .below(folder)
            .iter()
            .filter_map(|path| path.split('/').next().map(str::to_owned))
            .collect();
        names.sort();
        names.dedup();
        if names.is_empty() {
            return Err(ErrorKind::NotFound.into());
        }
        Ok(names)
    }
    fn real_path(&self, path: &str) -> io::Result<String> {
        self.check_allowed(path)?;
        let files = self.files();
        let mut above = path.match_indices('/').map(|(end, _)| &path[..end]);
        if above.any(|parent| files.contains_key(parent)) {
            return Err(ErrorKind::NotADirectory.into());
        }
        self.kind_of(path).ok_or(ErrorKind::NotFound)?;
        Ok(path.to_owned())
    }
    fn read(&self, _: &str) -> io::Result<Vec<u8>> {
        unreachable!()
    }
    fn identity(&self, _: &str) -> io::Result<FileIdentity> {
        unreachable!()
    }
    fn is_executable(&self, _: &str) -> bool {
        unreachable!()
    }
    fn read_start(&self, _: &str, _: usize) -> io::Result<Vec<u8>> {
        unreachable!()
    }
    fn write(&self, _: &str, _: &[u8]) -> io::Result<()> {
        unreachable!()
    }
    fn copy(&self, _: &str, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn rename(&self, _: &str, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn remove_file(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn remove_directory(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn remove_tree(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn create_directories(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn create_private_directory(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn make_private(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn create_temp_directory(&self, _: &str) -> io::Result<String> {
        unreachable!()
    }
}

/// How moving a worktree aside and removing it in place end.
#[derive(Clone, Default)]
pub struct RemovalAnswers {
    pub aside: Value,
    pub removed: Value,
    /// What another part of the app does to the rows during the move.
    pub meanwhile: Option<String>,
}

fn removal_answer(answer: &Value) -> Result<bool, Caught> {
    answer.as_str().map_or_else(
        || Ok(answer.as_bool().unwrap_or(false)),
        |message| Err(failure(message)),
    )
}

/// One answer of a look for left processes, and what comes after it.
#[derive(Default)]
pub struct Look {
    pub found: Vec<LeftoverEntry>,
    pub late: Vec<LeftoverEntry>,
    pub fails_with: Option<String>,
}

pub struct World {
    pub thread: TestThread,
    pub rows: Rc<TestRows>,
    pub disk: Arc<MemoryDisk>,
    pub log: Log,
    pub reports: Arc<SentReports>,
    pub uploads: Arc<NoUploads>,
    /// Worktrees being set up.
    pub held: RefCell<HashSet<String>>,
    pub held_once_ended: RefCell<Vec<String>>,
    /// Worktrees that a setup starts in while their links come out.
    pub held_while_clearing: RefCell<HashSet<String>>,
    pub stuck_links: RefCell<HashSet<String>>,
    pub undeletable: RefCell<HashSet<String>>,
    pub is_move_refused: Cell<bool>,
    pub removals: RefCell<HashMap<String, RemovalAnswers>>,
    pub branches: RefCell<HashMap<String, String>>,
    /// Each question for more than one branch.
    pub looked_ahead: RefCell<Vec<Vec<String>>>,
    pub failing_git: RefCell<Vec<&'static str>>,
    pub listing: RefCell<Option<String>>,
    pub is_on_host: Cell<bool>,
    pub sessions: RefCell<Vec<Session>>,
    pub running: RefCell<Vec<String>>,
    pub fails_at: RefCell<Option<String>>,
    pub looks: RefCell<VecDeque<Look>>,
    pub is_stopping_enabled: Cell<bool>,
    /// `None` is a failure to read them.
    pub distros: RefCell<Option<Vec<String>>>,
    /// What is done to the rows before the next lock is given.
    pub before_lock: RefCell<Option<String>>,
    locks: Rc<Cell<usize>>,
}

impl World {
    pub fn with_rows(statements: &[String]) -> Rc<Self> {
        Rc::new(Self {
            thread: TestThread::starting_at(NOW_MS),
            rows: TestRows::with_rows(statements),
            disk: Arc::default(),
            log: Log::default(),
            reports: Arc::default(),
            uploads: Arc::default(),
            held: RefCell::default(),
            held_once_ended: RefCell::default(),
            held_while_clearing: RefCell::default(),
            stuck_links: RefCell::default(),
            undeletable: RefCell::default(),
            is_move_refused: Cell::default(),
            removals: RefCell::default(),
            branches: RefCell::default(),
            looked_ahead: RefCell::default(),
            failing_git: RefCell::default(),
            listing: RefCell::default(),
            is_on_host: Cell::default(),
            sessions: RefCell::default(),
            running: RefCell::default(),
            fails_at: RefCell::default(),
            looks: RefCell::default(),
            is_stopping_enabled: Cell::default(),
            distros: RefCell::new(Some(Vec::new())),
            before_lock: RefCell::default(),
            locks: Rc::default(),
        })
    }

    pub fn session_disk(&self) -> SessionDisk {
        SessionDisk {
            files: self.disk.clone(),
            platform: Platform::Linux,
        }
    }

    pub fn cleanup(self: &Rc<Self>) -> ResourceCleanup<FakeWorktrees, FakeGit> {
        ResourceCleanup {
            main: self.thread.main.clone(),
            rows: self.rows.clone(),
            disk: self.session_disk(),
            worktrees: FakeWorktrees(Rc::clone(self)),
            git: FakeGit(Rc::clone(self)),
            sessions: Rc::new(FakeSessions(Rc::clone(self))),
            app: Rc::new(FakeApp(Rc::clone(self))),
            leftovers: Rc::new(FakeLeftovers(Rc::clone(self))),
            uploads: Uploads {
                files: self.uploads.clone(),
                outside: self.uploads.clone(),
                holds_folder: Arc::new(|_| false),
            },
            workflows: Rc::new(|_, _| Ok(None)),
            reports: self.reports.clone(),
            memory: Rc::new(CleanupMemory::new("2026-12-23T00:00:00.000Z".to_owned())),
        }
    }

    pub fn select(&self, query: &str) -> Vec<Value> {
        select(&self.rows, query)
    }

    pub fn workflow(&self, id: &str) -> Workflow {
        let rows: &dyn ProjectRows = &*self.rows;
        let workflow = rows.read(|connection, stamps| {
            WorkflowRepository::new(connection, stamps, &NoFailures).get_by_id(id)
        });
        workflow.unwrap().unwrap()
    }

    pub fn tasks_left(&self) -> Vec<Value> {
        self.select(
            "SELECT id, worktree_path, branch_name, resolved_base_branch, session_id, head_sha FROM tasks ORDER BY id",
        )
    }

    pub fn ids_left(&self, table: &str) -> Vec<Value> {
        let rows = self.select(&format!("SELECT id FROM {table} ORDER BY id"));
        rows.iter().map(|row| row["id"].clone()).collect()
    }

    fn mark_of(&self, folder: &str) -> Result<Option<String>, Caught> {
        let files = self.disk.files();
        let Some(pointer) = files.get(&format!("{folder}/.git")) else {
            return Ok(None);
        };
        let admin = pointer.trim().trim_start_matches("gitdir: ");
        if admin.contains(':') {
            return Err(failure(
                "its .git file names a folder in another operating system's form",
            ));
        }
        let mark = files.get(&format!("{admin}/kangentic-task"));
        Ok(mark
            .map(|mark| mark.trim().to_owned())
            .filter(|mark| !mark.is_empty()))
    }

    fn fail_at(&self, step: &str) -> Result<(), Caught> {
        if self.fails_at.borrow().as_deref() == Some(step) {
            return Err(failure(&format!("{step} failed")));
        }
        Ok(())
    }
}

pub struct NoFailures;

impl FailureLog for NoFailures {
    fn report(&self, _: &(dyn Error + 'static), _: &'static str) {
        unreachable!()
    }
    fn degraded(&self, _: &(dyn Error + 'static), _: SoftAccess) {
        unreachable!()
    }
}

pub struct Owned(PathBuf);

impl VerifiedOwnership for Owned {
    fn project_path(&self) -> &Path {
        &self.0
    }
}

pub fn owned() -> Owned {
    Owned(PathBuf::from(PROJECT))
}

pub struct FakeWorktrees(pub Rc<World>);

impl CleanupWorktrees for FakeWorktrees {
    type Ownership = Owned;
    type Removals = FakeRemovals;

    fn read_task_mark<'a>(
        &'a self,
        folder: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<String>, Caught>> {
        Box::pin(async move { self.0.mark_of(folder) })
    }
    fn is_marked_for_another_task<'a>(
        &'a self,
        folder: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, bool> {
        let mark = self.0.mark_of(folder);
        Box::pin(async move { mark.map_or(true, |mark| mark.is_some_and(|mark| mark != task_id)) })
    }
    fn is_creation_in_flight(&self, folder: &str) -> bool {
        self.0.held.borrow().contains(folder)
    }
    fn is_spare(&self, folder_name: &str) -> bool {
        folder_name.starts_with("spare_")
    }
    fn clear_links<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(async move {
            self.0.log.push(json!(["clear-links", folder]));
            if self.0.held_while_clearing.borrow_mut().remove(folder) {
                self.0.held.borrow_mut().insert(folder.to_owned());
            }
            !self.0.stuck_links.borrow().contains(folder)
        })
    }
    fn remove_with_retry<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, Result<(), Caught>> {
        Box::pin(async move {
            self.0.log.push(json!(["delete", folder]));
            if self.0.undeletable.borrow().contains(folder) {
                return Err(failure("EPERM"));
            }
            self.0.disk.delete(folder);
            Ok(())
        })
    }
    fn move_into_set_aside<'a>(
        &'a self,
        project_path: &'a str,
        kind: SetAsideKind,
        folder: &'a str,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move {
            assert_eq!(project_path, PROJECT);
            self.0.log.push(json!([
                "set-aside",
                format!("{kind:?}").to_lowercase(),
                folder
            ]));
            if !self.0.is_move_refused.get() {
                self.0.disk.delete(folder);
            }
        })
    }
    fn purge_expired_set_aside<'a>(
        &'a self,
        ownership: &'a Owned,
        now_ms: i64,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move {
            assert_eq!(ownership.project_path(), Path::new(PROJECT));
            self.0.log.push(json!(["purge-set-aside", now_ms]));
        })
    }
    fn schedule_removed_worktree_deletion(&self, project_path: &str) {
        self.0.log.push(json!(["schedule-deletion", project_path]));
    }
    fn removals<'a>(
        &'a self,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<FakeRemovals, Caught>> {
        assert_eq!(project_path, PROJECT);
        let removals = FakeRemovals(Rc::clone(&self.0));
        Box::pin(async move { Ok(removals) })
    }
}

pub struct FakeRemovals(Rc<World>);

thread_local! {
    /// The work given to `in_turn` can go to another thread, so it finds the log here.
    static REMOVAL_LOG: RefCell<Option<Rc<World>>> = const { RefCell::new(None) };
}

fn in_world<Answer>(work: impl FnOnce(&World) -> Answer) -> Answer {
    REMOVAL_LOG.with_borrow(|world| work(world.as_ref().unwrap()))
}

impl DoneRemovals for FakeRemovals {
    fn in_turn(
        &self,
        label: String,
        work: BoxFuture<'static, Result<bool, Caught>>,
    ) -> LocalBoxFuture<'_, Result<bool, Caught>> {
        // 10 is the priority of what nobody waits for.
        self.0.log.push(json!(["in-turn", label, 10]));
        REMOVAL_LOG.set(Some(Rc::clone(&self.0)));
        Box::pin(work)
    }

    fn move_aside(
        &self,
        task: &Task,
        folder: &str,
        timeout: Duration,
    ) -> BoxFuture<'static, Result<bool, Caught>> {
        let answers = self.0.removals.borrow()[&task.id].clone();
        let entry = json!([
            "aside",
            folder,
            task.id,
            task.branch_name,
            timeout.as_millis() as u64
        ]);
        Box::pin(async move {
            in_world(|world| {
                world.log.push(entry);
                if let Some(meanwhile) = &answers.meanwhile {
                    world.rows.execute(meanwhile);
                }
            });
            removal_answer(&answers.aside)
        })
    }

    fn remove_in_place(
        &self,
        task: &Task,
        folder: &str,
        timeout: Duration,
        reap_left_running: bool,
    ) -> BoxFuture<'static, Result<bool, Caught>> {
        let answers = self.0.removals.borrow()[&task.id].clone();
        let entry = json!([
            "remove",
            folder,
            task.id,
            task.branch_name,
            timeout.as_millis() as u64,
            reap_left_running,
            "fast",
            "startup_retry"
        ]);
        Box::pin(async move {
            in_world(|world| world.log.push(entry));
            removal_answer(&answers.removed)
        })
    }
}

pub struct FakeGit(pub Rc<World>);

impl FakeGit {
    fn note(&self, args: &[&str]) {
        let entry: Vec<&str> = ["git"].into_iter().chain(args.iter().copied()).collect();
        self.0.log.push(json!(entry));
    }
}

impl CleanupGit for FakeGit {
    fn run_here<'a>(
        &'a self,
        project_path: &'a str,
        args: &'a [&'a str],
    ) -> LocalBoxFuture<'a, Result<(), ExecError>> {
        assert_eq!(project_path, PROJECT);
        Box::pin(async move {
            self.note(args);
            let is_done = match args {
                ["worktree", verb, ..] if self.0.failing_git.borrow().contains(verb) => false,
                ["worktree", "remove", "--force", folder] => {
                    self.0.disk.delete(folder);
                    true
                }
                ["worktree", "prune"] => true,
                [.., branch] => self.0.branches.borrow().contains_key(*branch),
                [] => unreachable!(),
            };
            is_done
                .then_some(())
                .ok_or_else(|| ExecError::HostExited("git failed".to_owned()))
        })
    }
    fn local_branch_sha<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
    ) -> LocalBoxFuture<'a, Option<String>> {
        assert_eq!(project_path, PROJECT);
        Box::pin(async move {
            self.note(&[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ]);
            let branches = self.0.branches.borrow();
            branches.get(branch).filter(|sha| sha.len() == 40).cloned()
        })
    }
    fn list_worktrees<'a>(
        &'a self,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<String, GitError>> {
        assert_eq!(project_path, PROJECT);
        Box::pin(async move {
            self.note(&["worktree", "list", "--porcelain"]);
            let listing = self.0.listing.borrow().clone();
            listing.ok_or_else(|| GitDirectoryMissingError::default().into())
        })
    }
    fn runs_on_host(&self, _: &str) -> bool {
        self.0.is_on_host.get()
    }
    fn branches<'a>(&'a self, project_path: &'a str) -> Box<dyn BranchLook + 'a> {
        assert_eq!(project_path, PROJECT);
        Box::new(self)
    }
}

/// Notes the question of the original where the port looks its answer up.
impl BranchLook for &FakeGit {
    fn look_ahead(&self, names: Vec<String>) -> LocalBoxFuture<'_, ()> {
        self.0.looked_ahead.borrow_mut().push(names);
        Box::pin(async {})
    }
    fn is_there<'a>(&'a self, name: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(async move {
            self.note(&["rev-parse", "--verify", name]);
            self.0.branches.borrow().contains_key(name)
        })
    }
}

struct FakeSessions(Rc<World>);

impl SessionEnds for FakeSessions {
    fn kill(&self, session_id: &str) -> Result<(), Caught> {
        self.0.log.push(json!(["kill", session_id]));
        self.0.fail_at("kill")
    }
    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        self.0.log.push(json!(["await-exit", session_id]));
        let held = self.0.held_once_ended.take();
        self.0.held.borrow_mut().extend(held);
        let exited = self.0.fail_at("exit");
        Box::pin(async move { exited })
    }
    fn remove(&self, session_id: &str) -> Result<(), Caught> {
        self.0.log.push(json!(["remove", session_id]));
        self.0.fail_at("remove")
    }
}

impl CleanupSessions for FakeSessions {
    fn list_sessions(&self) -> Vec<Session> {
        self.0.sessions.borrow().clone()
    }
    fn reap_task_processes(
        &self,
        project_path: &str,
        tasks: Vec<EndedTask>,
        wsl_distros: Vec<String>,
        late: LateEntries,
    ) -> LocalBoxFuture<'static, Result<Vec<LeftoverEntry>, Caught>> {
        let tasks: Vec<Value> = tasks
            .into_iter()
            .map(|task| json!({ "id": task.id, "worktreePath": task.worktree_path }))
            .collect();
        self.0.log.push(json!([
            "reap",
            project_path,
            tasks,
            wsl_distros,
            "startup_sweep"
        ]));
        let look = self.0.looks.borrow_mut().pop_front().unwrap_or_default();
        Box::pin(async move {
            if let Some(message) = look.fails_with {
                return Err(failure(&message));
            }
            if !look.late.is_empty() {
                late(&look.late);
            }
            Ok(look.found)
        })
    }
}

struct Locked(Rc<Cell<usize>>);

impl Drop for Locked {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

struct FakeApp(Rc<World>);

impl CleanupApp for FakeApp {
    fn lock_task<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, TaskLock> {
        Box::pin(async move {
            if let Some(change) = self.0.before_lock.take() {
                self.0.rows.execute(&change);
            }
            assert_eq!(
                self.0.locks.replace(1),
                0,
                "a second lock while one is held"
            );
            Box::new(Locked(Rc::clone(&self.0.locks))) as TaskLock
        })
    }
    fn wait_for_churn_read<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move { self.0.log.push(json!(["churn", folder])) })
    }
    fn remove_session_folders<'a>(
        &'a self,
        project_path: &'a str,
        session_ids: Vec<String>,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move {
            assert_eq!(self.0.locks.get(), 0, "the task is still locked");
            if session_ids.is_empty() {
                return;
            }
            self.0.log.push(json!(["remove-folders"]));
            for id in session_ids {
                if !self.0.running.borrow().contains(&id) {
                    self.0
                        .disk
                        .delete(&format!("{project_path}/.kangentic/sessions/{id}"));
                }
            }
        })
    }
    fn left_running(&self, entries: &[LeftoverEntry]) -> LeftRunning {
        let left = entries.iter().filter(|entry| {
            entry.place == LeftoverProcessPlace::Worktree
                && entry.outcome != LeftoverProcessOutcome::Stopped
        });
        Rc::new(left.map(|entry| entry.task_id.clone()).collect())
    }
    fn holds_pr_identity(&self, task: &Task) -> bool {
        task.pr_number.is_some() || task.head_sha.is_some() || task.pushed_branch.is_some()
    }
}

struct FakeLeftovers(Rc<World>);

impl LeftoverSweep for FakeLeftovers {
    fn is_stopping_enabled(&self) -> bool {
        self.0.is_stopping_enabled.get()
    }
    fn report(&self, entries: &[LeftoverEntry], task_titles: &IndexMap<String, String>) {
        let titles: Vec<_> = task_titles.iter().collect();
        self.0.log.push(json!(["report", entries, titles]));
    }
    fn keep(&self, entries: &[LeftoverEntry]) {
        self.0.log.push(json!(["kept", entries]));
    }
    fn wsl_distros_of(&self, task_ids: &[String]) -> Result<Vec<String>, Caught> {
        self.0.log.push(json!(["distros", task_ids]));
        let distros = self.0.distros.borrow().clone();
        distros.ok_or_else(|| failure("no such table"))
    }
}

/// What was reported.
#[derive(Default)]
pub struct SentReports(Mutex<Vec<(String, ReportDetails)>>);

impl SentReports {
    pub fn take(&self) -> Vec<(String, ReportDetails)> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

impl ErrorReports for SentReports {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        self.0.lock().unwrap().push((error.to_string(), details));
        true
    }
    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// A project that no phone sent a file to.
#[derive(Default)]
pub struct NoUploads {
    pub asked: Mutex<Vec<PathBuf>>,
}

impl outside::Files for NoUploads {
    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        unreachable!()
    }
    fn write(&self, _: &Path, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn create_folder(&self, _: &Path) -> io::Result<()> {
        unreachable!()
    }
    fn rename(&self, _: &Path, _: &Path) -> io::Result<()> {
        unreachable!()
    }
}

impl UploadFiles for NoUploads {
    fn names_in(&self, folder: &Path) -> io::Result<Vec<String>> {
        self.asked.lock().unwrap().push(folder.to_owned());
        Err(ErrorKind::NotFound.into())
    }
    fn write_at(&self, _: &Path, _: u64, _: &[u8]) -> io::Result<()> {
        unreachable!()
    }
    fn remove_folder(&self, _: &Path) -> io::Result<()> {
        unreachable!()
    }
}

impl SweepOutside for NoUploads {
    fn is_shutting_down(&self) -> bool {
        false
    }
    fn delete_tree<'a>(&'a self, _: &'a Path) -> DeletingTree<'a> {
        unreachable!()
    }
}
