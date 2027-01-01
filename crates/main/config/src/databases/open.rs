//! The connections this process has open (`database.ts`).
//!
//! The original runs every read and write on one thread, so nothing gets between two statements of one piece of
//! work. [`Databases`] keeps that: a thread that has a connection has all of them, and any other thread waits
//! until it lets go. Asking again on the same thread is free, so a function can take its own connection while
//! its caller holds one.
//!
//! A [`DatabaseConnection`] is not `Send`, so it cannot be kept across an `.await` of a task that moves between
//! threads. Work that takes a [`DatabaseHandle`] across one asks for the connection again afterwards.

use std::cell::{Cell, OnceCell, RefCell};
use std::error::Error;
use std::marker::PhantomData;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_database::{
    Stamps, attach_project, open_global, open_project, project_database_path,
    set_wal_auto_checkpoint,
};
use kangentic_db_repositories::{GlobalDatabase, RepositoryError};
use parking_lot::{
    ArcReentrantMutexGuard, RawMutex, RawThreadId, ReentrantMutex, ReentrantMutexGuard,
};
use rusqlite::{Connection, OpenFlags};

use super::OpenError;
use crate::config::AppPaths;
use crate::disk::Disk;

type Held<T> = ArcReentrantMutexGuard<RawMutex, RawThreadId, T>;
type Shared = Arc<ReentrantMutex<Connection>>;

/// Statements a connection keeps ready. The original keeps every one it is asked to.
const KEPT_STATEMENTS: usize = 64;

/// How long a look at a database that is not open waits for a lock. A held one fails the look, and the caller
/// tries again later.
const PEEK_BUSY_TIMEOUT: Duration = Duration::from_millis(100);

/// How this process opens a project's database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectAccess {
    /// Makes it, and brings it up to date. The app's main process.
    Owner,
    /// Only opens one that is there. The search worker, which would race the app over the tables.
    Guest,
}

/// Runs once on each new connection to a project, and can refuse it.
pub type ProjectInitializer =
    Arc<dyn Fn(&Connection) -> Result<(), Box<dyn Error + Send + Sync>> + Send + Sync>;

/// Told of every database that did not open, before the caller is. Only the app's main process sets one,
/// because the search worker cannot report.
pub type OpenFailureNotifier = Arc<dyn Fn(&OpenError) + Send + Sync>;

thread_local! {
    /// How often this thread has the databases. Only a debug build counts.
    static HELD: Cell<usize> = const { Cell::new(0) };
}

/// Counts one more for as long as it is there. It stays on its thread.
struct HeldHere(PhantomData<*const ()>);

impl HeldHere {
    fn new() -> Self {
        if cfg!(debug_assertions) {
            HELD.set(HELD.get() + 1);
        }
        Self(PhantomData)
    }
}

impl Drop for HeldHere {
    fn drop(&mut self) {
        if cfg!(debug_assertions) {
            HELD.set(HELD.get() - 1);
        }
    }
}

/// Call this before a thread waits for another one. The other may want a database first, and then both wait for ever.
///
/// # Panics
/// In a debug build, when this thread has a database.
pub fn debug_assert_none_held() {
    debug_assert_eq!(
        HELD.get(),
        0,
        "this thread waits for another one while it has a database"
    );
}

/// See [`Databases::hold`].
pub(crate) struct Turn<'databases> {
    _open: ReentrantMutexGuard<'databases, RefCell<Open>>,
    _here: HeldHere,
}

/// Every open database of this process.
pub struct Databases {
    paths: AppPaths,
    disk: Arc<dyn Disk>,
    stamps: Arc<dyn Stamps + Send + Sync>,
    access: ProjectAccess,
    open: Arc<ReentrantMutex<RefCell<Open>>>,
}

#[derive(Default)]
struct Open {
    global: Option<Shared>,
    projects: IndexMap<String, Shared>,
    /// None is `SQLite`'s usual 1000 pages.
    wal_auto_checkpoint: Option<u32>,
    initializer: Option<ProjectInitializer>,
    notifier: Option<OpenFailureNotifier>,
}

/// A connection, held for as long as this value is there. Let go of it as soon as the work is done.
pub struct DatabaseConnection {
    // Dropped in this order, so no other thread gets the turn while the connection is still held.
    connection: Held<Connection>,
    turn: Held<RefCell<Open>>,
    _here: HeldHere,
}

impl Deref for DatabaseConnection {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.connection
    }
}

impl DatabaseConnection {
    /// The same connection for later, without holding it.
    #[must_use]
    pub fn handle(&self) -> DatabaseHandle {
        DatabaseHandle {
            connection: Arc::downgrade(Held::<Connection>::remutex(&self.connection)),
            turn: Arc::clone(Held::<RefCell<Open>>::remutex(&self.turn)),
        }
    }
}

/// A connection that work comes back to after waiting for something else. The database can be closed by then.
#[derive(Clone)]
pub struct DatabaseHandle {
    connection: Weak<ReentrantMutex<Connection>>,
    turn: Arc<ReentrantMutex<RefCell<Open>>>,
}

/// The connection was closed since. Outside a quit that happens only when its project was removed, so a caller
/// that raced the removal leaves it unreported (`isClosedConnectionError`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("The database connection is not open")]
pub struct ConnectionClosed;

impl DatabaseHandle {
    /// # Errors
    /// When the database was closed since.
    pub fn connection(&self) -> Result<DatabaseConnection, ConnectionClosed> {
        let turn = self.turn.lock_arc();
        let shared = self.connection.upgrade().ok_or(ConnectionClosed)?;
        Ok(DatabaseConnection {
            connection: shared.lock_arc(),
            turn,
            _here: HeldHere::new(),
        })
    }
}

impl Databases {
    #[must_use]
    pub fn new(
        paths: AppPaths,
        disk: Arc<dyn Disk>,
        stamps: Arc<dyn Stamps + Send + Sync>,
        access: ProjectAccess,
    ) -> Self {
        Self {
            paths,
            disk,
            stamps,
            access,
            open: Arc::default(),
        }
    }

    #[must_use]
    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    #[must_use]
    pub fn stamps(&self) -> &dyn Stamps {
        &*self.stamps
    }

    /// Keeps every other thread away from the databases, without opening one. A caller with a lock of its own
    /// takes this first, or it could wait for a thread that waits for that lock.
    pub(crate) fn hold(&self) -> Turn<'_> {
        Turn {
            _open: self.open.lock(),
            _here: HeldHere::new(),
        }
    }

    /// Set the write-ahead log's checkpoint, in pages, on every project's connection and on those opened later.
    /// 0 while the search worker does it for both processes, and None for `SQLite`'s usual 1000.
    pub fn set_wal_auto_checkpoint(&self, pages: Option<u32>) {
        let turn = self.open.lock();
        turn.borrow_mut().wal_auto_checkpoint = pages;
        for connection in turn.borrow().projects.values() {
            set_wal_auto_checkpoint(&connection.lock(), pages);
        }
    }

    /// Set what runs on each new connection to a project. The search worker loads its extension there.
    pub fn set_project_initializer(&self, initializer: ProjectInitializer) {
        self.open.lock().borrow_mut().initializer = Some(initializer);
    }

    pub fn set_open_failure_notifier(&self, notifier: Option<OpenFailureNotifier>) {
        self.open.lock().borrow_mut().notifier = notifier;
    }

    /// The global database, opened the first time. One that failed to open is tried again the next time.
    ///
    /// # Errors
    /// When the app's folders cannot be made, or the database does not open.
    pub fn global(&self) -> Result<DatabaseConnection, OpenError> {
        let turn = self.open.lock_arc();
        let found = turn.borrow().global.clone();
        if let Some(shared) = found {
            return Ok(held(&shared, turn));
        }
        self.paths.ensure_folders(&*self.disk)?;
        let opened = open_global(self.paths.guard(), &*self.stamps);
        let connection = opened.map_err(|failure| failed(&turn, failure.into()))?;
        let shared = share(connection);
        turn.borrow_mut().global = Some(Arc::clone(&shared));
        Ok(held(&shared, turn))
    }

    /// The global database for repositories that open it only when they need it.
    #[must_use]
    pub fn global_when_needed(&self) -> GlobalWhenNeeded<'_> {
        GlobalWhenNeeded {
            databases: self,
            connection: OnceCell::new(),
        }
    }

    /// Close the global database, so that the next use opens the file again. This is what makes the dialog's
    /// Retry button mean something.
    pub fn reset_global(&self) {
        let turn = self.open.lock();
        let closed = turn.borrow_mut().global.take();
        drop(closed);
    }

    /// A project's database, opened the first time.
    ///
    /// # Errors
    /// When the app's folders cannot be made, or the database does not open.
    pub fn project(&self, project_id: &str) -> Result<DatabaseConnection, OpenError> {
        let turn = self.open.lock_arc();
        let (found, pages, initializer) = {
            let open = turn.borrow();
            (
                open.projects.get(project_id).cloned(),
                open.wal_auto_checkpoint,
                open.initializer.clone(),
            )
        };
        if let Some(shared) = found {
            return Ok(held(&shared, turn));
        }
        let opened = match self.access {
            ProjectAccess::Owner => {
                self.paths.ensure_folders(&*self.disk)?;
                open_project(self.paths.guard(), project_id, pages, &*self.stamps)
            }
            ProjectAccess::Guest => attach_project(self.paths.guard(), project_id, pages),
        };
        let connection = opened.map_err(|failure| failed(&turn, failure.into()))?;
        if let Some(initializer) = initializer
            && let Err(error) = initializer(&connection)
        {
            // A refused connection is closed before anyone hears of it, or a retry would meet its lock on Windows.
            drop(connection);
            return Err(failed(&turn, OpenError::Initialize(error)));
        }
        let shared = share(connection);
        turn.borrow_mut()
            .projects
            .insert(project_id.to_owned(), Arc::clone(&shared));
        Ok(held(&shared, turn))
    }

    pub fn close_project(&self, project_id: &str) {
        let turn = self.open.lock();
        let closed = turn.borrow_mut().projects.shift_remove(project_id);
        drop(closed);
    }

    /// The projects whose databases are open here, in the order they were opened.
    #[must_use]
    pub fn open_project_ids(&self) -> Vec<String> {
        self.open.lock().borrow().projects.keys().cloned().collect()
    }

    /// A project's database, only when it is open here already. Work that comes late, such as a last transcript
    /// write, must not bring the file of a deleted project back.
    #[must_use]
    pub fn open_project(&self, project_id: &str) -> Option<DatabaseConnection> {
        let turn = self.open.lock_arc();
        let shared = turn.borrow().projects.get(project_id).cloned()?;
        Some(held(&shared, turn))
    }

    /// A project's database for an id that another record stored, and that can outlive its project. None when
    /// there is no file: it never makes one.
    ///
    /// # Errors
    /// When the file is there and does not open.
    pub fn existing_project(
        &self,
        project_id: &str,
    ) -> Result<Option<DatabaseConnection>, OpenError> {
        // Until the file is open, or a removal could take it away in between, and opening would make it again.
        let _turn = self.hold();
        if let Some(connection) = self.open_project(project_id) {
            return Ok(Some(connection));
        }
        match self.project_file(project_id) {
            Some(_) => self.project(project_id).map(Some),
            None => Ok(None),
        }
    }

    /// Read a project's database that is not open here, and close it again. It is not brought up to date, so
    /// `read` can meet older tables. None when there is no file.
    ///
    /// The connection can write although `read` must not: only such a one takes the write-ahead log's files away
    /// when it is the last to close.
    ///
    /// # Errors
    /// When the file does not open, and what `read` returned.
    pub fn peek_project<T, E: From<rusqlite::Error>>(
        &self,
        project_id: &str,
        read: impl FnOnce(&Connection) -> Result<T, E>,
    ) -> Result<Option<T>, E> {
        let _turn = self.hold();
        let Some(file) = self.project_file(project_id) else {
            return Ok(None);
        };
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(file, flags)?;
        connection.busy_timeout(PEEK_BUSY_TIMEOUT)?;
        read(&connection).map(Some)
    }

    /// Where the project's database is, when there is one. An id that is no plain name has none, and a link is
    /// not followed, because it could lead to the daily app's data.
    fn project_file(&self, project_id: &str) -> Option<PathBuf> {
        let file = project_database_path(self.paths.guard(), project_id).ok()?;
        let through_link = file.ancestors().take(2).any(|path| self.disk.is_link(path));
        (!through_link && self.disk.exists(&file)).then_some(file)
    }

    /// Close every database, when the app quits.
    pub fn close_all(&self) {
        let turn = self.open.lock();
        let (global, projects) = {
            let mut open = turn.borrow_mut();
            (open.global.take(), std::mem::take(&mut open.projects))
        };
        drop(global);
        drop(projects);
    }
}

fn share(connection: Connection) -> Shared {
    connection.set_prepared_statement_cache_capacity(KEPT_STATEMENTS);
    Arc::new(ReentrantMutex::new(connection))
}

fn held(shared: &Shared, turn: Held<RefCell<Open>>) -> DatabaseConnection {
    DatabaseConnection {
        connection: shared.lock_arc(),
        turn,
        _here: HeldHere::new(),
    }
}

/// Tells the notifier, and hands the error on.
fn failed(turn: &Held<RefCell<Open>>, error: OpenError) -> OpenError {
    let notifier = turn.borrow().notifier.clone();
    if let Some(notifier) = notifier {
        notifier(&error);
    }
    error
}

/// [`Databases::global`] for the repositories of the global database. It holds the connection from its first use,
/// so make one for each piece of work.
pub struct GlobalWhenNeeded<'databases> {
    databases: &'databases Databases,
    connection: OnceCell<DatabaseConnection>,
}

impl GlobalDatabase for GlobalWhenNeeded<'_> {
    fn connection(&self) -> Result<&Connection, RepositoryError> {
        if let Some(connection) = self.connection.get() {
            return Ok(connection);
        }
        let connection = self.databases.global()?;
        Ok(self.connection.get_or_init(|| connection))
    }
}
