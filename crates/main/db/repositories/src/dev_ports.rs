//! Which dev server ports each task holds (`dev-port-repository.ts`), in the global database, because a port
//! belongs to the whole computer.
//!
//! A row only says who asked for a port. Whether it is free is found out by opening it. So nothing here fails:
//! when the global database cannot be reached, every task holds no port, and [`FailureLog::degraded`] hears of
//! it. A task still starts, and a task is still deleted.

use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_database::Stamps;
use kangentic_shared_types::{DevPortLease, Number};

use crate::error::Result;
use crate::outside::{FailureLog, GlobalDatabase, SoftAccess, softly};
use crate::sql::{Row, all, column, first, run};

type Listener =
    Arc<dyn Fn() -> std::result::Result<(), Box<dyn Error + Send + Sync>> + Send + Sync>;

/// Who is told when a port is claimed or released. The app has one, which outlives every repository.
#[derive(Default)]
pub struct DevPortListeners {
    listeners: Mutex<Listeners>,
}

#[derive(Default)]
struct Listeners {
    last: u64,
    all: Vec<(DevPortListener, Listener)>,
}

/// Names a listener, to take it off again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DevPortListener(u64);

impl DevPortListeners {
    /// Adds a listener. It has to be quick, because the caller waits for it. It may run before the change is
    /// committed when the caller has a transaction open.
    pub fn on_change(
        &self,
        listener: impl Fn() -> std::result::Result<(), Box<dyn Error + Send + Sync>>
        + Send
        + Sync
        + 'static,
    ) -> DevPortListener {
        let mut listeners = self.lock();
        listeners.last += 1;
        let name = DevPortListener(listeners.last);
        listeners.all.push((name, Arc::new(listener)));
        name
    }

    /// Takes a listener off.
    pub fn remove(&self, listener: DevPortListener) {
        self.lock().all.retain(|(name, _)| *name != listener);
    }

    /// Tells every listener. One that fails is reported, and the others still hear of it.
    pub(crate) fn notify(&self, log: &dyn FailureLog) {
        // Not under the lock, so a listener may add or remove one.
        let listeners: Vec<Listener> = self
            .lock()
            .all
            .iter()
            .map(|(_, listener)| Arc::clone(listener))
            .collect();
        for listener in listeners {
            if let Err(error) = listener() {
                log.report(error.as_ref(), "dev_port_listener");
                tracing::warn!("[dev-ports] a ledger listener threw: {error}");
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Listeners> {
        self.listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

const fn access(operation: &'static str) -> SoftAccess {
    SoftAccess {
        operation,
        note: "Treating every task as holding no ports. Reservations will not persist until the global database is reachable.",
        tag: "[dev-ports]",
        expected: true,
    }
}

fn read(row: &Row<'_>) -> rusqlite::Result<DevPortLease> {
    Ok(DevPortLease {
        port: column(row, "port")?,
        project_id: column(row, "project_id")?,
        task_id: column(row, "task_id")?,
        allocated_at: column(row, "allocated_at")?,
    })
}

#[derive(Clone, Copy)]
pub struct DevPortRepository<'a> {
    database: &'a dyn GlobalDatabase,
    stamps: &'a dyn Stamps,
    listeners: &'a DevPortListeners,
    log: &'a dyn FailureLog,
}

impl<'a> DevPortRepository<'a> {
    #[must_use]
    pub fn new(
        database: &'a dyn GlobalDatabase,
        stamps: &'a dyn Stamps,
        listeners: &'a DevPortListeners,
        log: &'a dyn FailureLog,
    ) -> Self {
        Self {
            database,
            stamps,
            listeners,
            log,
        }
    }

    /// Every port that is held, lowest first.
    #[must_use]
    pub fn list_all(&self) -> Vec<DevPortLease> {
        self.softly("listAll", Vec::new(), || {
            let sql = "SELECT * FROM dev_ports ORDER BY port ASC";
            Ok(all(self.database.connection()?, sql, [], read)?)
        })
    }

    /// The ports a task holds, lowest first.
    #[must_use]
    pub fn list_for_task(&self, task_id: &str) -> Vec<DevPortLease> {
        self.softly("listForTask", Vec::new(), || {
            let sql = "SELECT * FROM dev_ports WHERE task_id = ? ORDER BY port ASC";
            Ok(all(self.database.connection()?, sql, [task_id], read)?)
        })
    }

    /// The lowest port a task holds.
    #[must_use]
    pub fn get_by_task_id(&self, task_id: &str) -> Option<DevPortLease> {
        self.list_for_task(task_id).into_iter().next()
    }

    #[must_use]
    pub fn get_by_port(&self, port: Number) -> Option<DevPortLease> {
        self.softly("getByPort", None, || {
            let sql = "SELECT * FROM dev_ports WHERE port = ?";
            Ok(first(self.database.connection()?, sql, [port.get()], read)?)
        })
    }

    /// Takes a port for a task. False when another task took it first, and when the database cannot be
    /// reached. A task may hold several.
    pub fn claim(&self, port: Number, project_id: &str, task_id: &str) -> bool {
        let claimed = self.softly("claim", false, || {
            let sql =
                "INSERT OR IGNORE INTO dev_ports (port, project_id, task_id, allocated_at) VALUES (?, ?, ?, ?)";
            let row = (port.get(), project_id, task_id, self.stamps.now());
            Ok(run(self.database.connection()?, sql, row)? > 0)
        });
        if claimed {
            self.listeners.notify(self.log);
        }
        claimed
    }

    /// Gives up every port of a task. The listeners are told even when it held none.
    pub fn release_by_task_id(&self, task_id: &str) {
        self.softly("releaseByTaskId", (), || {
            let sql = "DELETE FROM dev_ports WHERE task_id = ?";
            run(self.database.connection()?, sql, [task_id])?;
            Ok(())
        });
        self.listeners.notify(self.log);
    }

    fn softly<T>(
        &self,
        operation: &'static str,
        fallback: T,
        run: impl FnOnce() -> Result<T>,
    ) -> T {
        softly(self.log, access(operation), fallback, run())
    }
}
