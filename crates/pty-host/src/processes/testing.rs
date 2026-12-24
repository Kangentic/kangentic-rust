//! A made-up list of processes, for the tests.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::clock::Clock;
use kangentic_pty_output::process_tag::readers::windows::ProcessStart;
use kangentic_pty_output::process_tag::readers::windows::WindowsProcessRow;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;

use super::dead_root_orphans::{OrphanApi, PinnedRoot};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FakeProcess {
    pub pid: u32,
    pub parent_pid: u32,
    pub image: String,
    /// `None` for one of another user or session.
    pub started_at_ms: Option<i64>,
}

impl FakeProcess {
    pub(crate) fn row(&self) -> WindowsProcessRow {
        WindowsProcessRow {
            pid: self.pid,
            parent_pid: self.parent_pid,
            image: self.image.clone(),
        }
    }
}

pub(crate) fn process(pid: u32, parent_pid: u32, image: &str, started_at_ms: i64) -> FakeProcess {
    FakeProcess {
        pid,
        parent_pid,
        image: image.to_owned(),
        started_at_ms: Some(started_at_ms),
    }
}

/// Processes that can exit, as an agent does when it is asked to.
#[derive(Clone, Default)]
pub(crate) struct ProcessTable(Rc<State>);

#[derive(Default)]
struct State {
    alive: RefCell<IndexMap<u32, FakeProcess>>,
    /// The next owner of a pid, which takes it when the pid is to be ended.
    next_owners: RefCell<IndexMap<u32, FakeProcess>>,
    terminated: RefCell<Vec<u32>>,
    lists: Cell<usize>,
    /// When a shell started and ended. A shell that is not here cannot be pinned.
    roots: RefCell<IndexMap<u32, (i64, Option<i64>)>>,
    /// The shells that were pinned, and whether they still are.
    pins: RefCell<Vec<(u32, Rc<Cell<bool>>)>>,
}

impl ProcessTable {
    pub(crate) fn new(processes: &[FakeProcess]) -> Self {
        let table = Self::default();
        for process in processes {
            table.start(process.clone());
        }
        table
    }

    pub(crate) fn start(&self, process: FakeProcess) {
        self.0.alive.borrow_mut().insert(process.pid, process);
    }

    pub(crate) fn exit(&self, pid: u32) {
        self.0.alive.borrow_mut().shift_remove(&pid);
    }

    pub(crate) fn reuse_pid_before_terminate(&self, next_owner: FakeProcess) {
        self.0.next_owners.borrow_mut().insert(next_owner.pid, next_owner);
    }

    /// Every pid that was to be ended, in order, whether or not it was.
    pub(crate) fn terminated(&self) -> Vec<u32> {
        self.0.terminated.borrow().clone()
    }

    pub(crate) fn lists(&self) -> usize {
        self.0.lists.get()
    }

    #[expect(dead_code, reason = "the tests of the host's core pin a shell")]
    pub(crate) fn set_root(&self, pid: u32, started_at_ms: i64, exited_at_ms: Option<i64>) {
        self.0
            .roots
            .borrow_mut()
            .insert(pid, (started_at_ms, exited_at_ms));
    }

    /// Every shell that was pinned, and whether it still is.
    #[expect(dead_code, reason = "the tests of the host's core pin a shell")]
    pub(crate) fn pins(&self) -> Vec<(u32, bool)> {
        let pins = self.0.pins.borrow();
        pins.iter().map(|(pid, held)| (*pid, held.get())).collect()
    }
}

impl OrphanApi for ProcessTable {
    fn list_processes(&self) -> LocalBoxFuture<'static, Vec<WindowsProcessRow>> {
        self.0.lists.set(self.0.lists.get() + 1);
        let rows = self.0.alive.borrow().values().map(FakeProcess::row).collect();
        async move { rows }.boxed_local()
    }

    fn identity_of(&self, pid: u32) -> Option<ProcessStart> {
        let started_at_ms = self.0.alive.borrow().get(&pid)?.started_at_ms?;
        Some(ProcessStart {
            start_key: format!("key-{pid}-{started_at_ms}"),
            started_at_ms,
        })
    }

    fn terminate(&self, target: &ProcessIdentity) -> bool {
        self.0.terminated.borrow_mut().push(target.pid);
        let next_owner = self.0.next_owners.borrow_mut().shift_remove(&target.pid);
        if let Some(next_owner) = next_owner {
            self.start(next_owner);
        }
        let start = self.identity_of(target.pid);
        let is_same = start.is_some_and(|start| start.start_key == target.start_key);
        if is_same {
            self.exit(target.pid);
        }
        is_same
    }

    fn pin_root(&self, pid: u32, not_before_ms: i64) -> Option<Box<dyn PinnedRoot>> {
        let (started_at_ms, _) = *self.0.roots.borrow().get(&pid)?;
        if started_at_ms < not_before_ms {
            return None;
        }
        let held = Rc::new(Cell::new(true));
        self.0.pins.borrow_mut().push((pid, Rc::clone(&held)));
        Some(Box::new(FakePin {
            table: self.clone(),
            pid,
            started_at_ms,
            held,
        }))
    }
}

struct FakePin {
    table: ProcessTable,
    pid: u32,
    started_at_ms: i64,
    held: Rc<Cell<bool>>,
}

impl PinnedRoot for FakePin {
    fn started_at_ms(&self) -> i64 {
        self.started_at_ms
    }

    fn exited_at_ms(&self) -> Option<i64> {
        self.table.0.roots.borrow().get(&self.pid)?.1
    }
}

impl Drop for FakePin {
    fn drop(&mut self) {
        self.held.set(false);
    }
}

/// A clock that moves with tokio's, which a test can pause.
pub(crate) struct TokioClock {
    started: tokio::time::Instant,
    start_ms: i64,
}

impl From<i64> for TokioClock {
    fn from(start_ms: i64) -> Self {
        Self {
            started: tokio::time::Instant::now(),
            start_ms,
        }
    }
}

impl Clock for TokioClock {
    fn now_ms(&self) -> i64 {
        self.start_ms + i64::try_from(self.started.elapsed().as_millis()).unwrap()
    }
}
