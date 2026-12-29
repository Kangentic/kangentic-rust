//! The open databases, over real files in a folder of the test's own, and the dialog over windows that only note
//! what they are asked.

use std::collections::VecDeque;
use std::error::Error;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::{
    ConnectionClosed, Databases, DialogWindows, GlobalDatabaseDialog, MessageBox, OpenError,
    ProjectAccess, SoftDatabase, SoftlyOptions, debug_assert_none_held,
};
use kangentic_config::disk::LocalDisk;
use kangentic_config::outside::{
    ErrorReports, HandledReport, ReportLevel, ReportTags, ShutdownState,
};
use kangentic_database::{DatabaseKind, SystemStamps};
use kangentic_db_repositories::{GlobalDatabase, RepositoryError};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use rusqlite::Connection;
use tempfile::TempDir;

struct App {
    folder: TempDir,
    databases: Arc<Databases>,
    failures: Arc<Mutex<Vec<String>>>,
}

fn paths(folder: &Path) -> AppPaths {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(text(&folder.join("data"))),
        app_data: Some(text(&folder.join("settings"))),
        home: text(folder),
    })
    .unwrap()
}

fn databases(folder: &Path, access: ProjectAccess) -> Databases {
    Databases::new(
        paths(folder),
        Arc::new(LocalDisk),
        Arc::new(SystemStamps),
        access,
    )
}

fn app() -> App {
    let folder = tempfile::tempdir().unwrap();
    let databases = databases(folder.path(), ProjectAccess::Owner);
    let failures: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&failures);
    databases.set_open_failure_notifier(Some(Arc::new(move |error| {
        let (database, step) = error.step().unwrap();
        let database = if database == DatabaseKind::Global {
            "global"
        } else {
            "project"
        };
        log.lock()
            .unwrap()
            .push(format!("{database} {}", step.word()));
    })));
    App {
        folder,
        databases: Arc::new(databases),
        failures,
    }
}

impl App {
    fn failures(&self) -> Vec<String> {
        self.failures.lock().unwrap().clone()
    }

    fn project_file(&self, id: &str) -> std::path::PathBuf {
        self.databases.paths().project_database(id)
    }
}

fn lanes(connection: &Connection) -> i64 {
    connection
        .query_row("SELECT COUNT(*) FROM swimlanes", [], |row| row.get(0))
        .unwrap()
}

fn checkpoint(connection: &Connection) -> i64 {
    connection
        .query_row("PRAGMA wal_autocheckpoint", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn a_thread_with_a_database_may_not_wait_for_another_one() {
    let app = app();
    let is_refused = || std::panic::catch_unwind(debug_assert_none_held).is_err();
    assert!(!is_refused());
    let first = app.databases.project("one").unwrap();
    let second = app.databases.global().unwrap();
    assert!(is_refused());
    assert!(
        !thread::spawn(|| std::panic::catch_unwind(debug_assert_none_held).is_err())
            .join()
            .unwrap()
    );
    let handle = first.handle();
    drop(first);
    assert!(is_refused());
    drop(second);
    assert!(!is_refused());
    let again = handle.connection().unwrap();
    assert!(is_refused());
    drop(again);
    let peeked = app
        .databases
        .peek_project("one", |_| Ok::<_, rusqlite::Error>(is_refused()));
    assert_eq!(peeked.unwrap(), Some(true));
    assert!(!is_refused());
}

#[test]
fn a_database_is_opened_once_and_shared() {
    let app = app();
    {
        let first = app.databases.project("one").unwrap();
        first
            .execute_batch("CREATE TEMP TABLE only_here (id)")
            .unwrap();
        // The same thread gets it again while it holds it, and a temporary table shows it is the same one.
        let again = app.databases.project("one").unwrap();
        again
            .execute_batch("INSERT INTO only_here VALUES (1)")
            .unwrap();
        assert_eq!(lanes(&again), 7);
        let global = app.databases.global().unwrap();
        global
            .execute_batch("CREATE TEMP TABLE only_here (id)")
            .unwrap();
    }
    app.databases
        .global()
        .unwrap()
        .execute_batch("INSERT INTO only_here VALUES (1)")
        .unwrap();
    drop(app.databases.project("two").unwrap());
    assert_eq!(app.databases.open_project_ids(), ["one", "two"]);

    app.databases.close_project("one");
    app.databases.close_project("gone");
    assert_eq!(app.databases.open_project_ids(), ["two"]);
    assert!(app.databases.open_project("one").is_none());
    app.databases.close_all();
    assert!(app.databases.open_project_ids().is_empty());
    // Everything is closed, so Windows lets the files go.
    fs::remove_dir_all(app.databases.paths().config_dir()).unwrap();
    assert!(app.failures().is_empty());
}

#[test]
fn another_thread_waits_for_its_turn() {
    let app = app();
    let held = app.databases.project("one").unwrap();
    let (sender, receiver) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(|| {
            drop(app.databases.global().unwrap());
            sender.send(()).unwrap();
        });
        assert!(receiver.recv_timeout(Duration::from_millis(200)).is_err());
        drop(held);
        receiver.recv_timeout(Duration::from_secs(30)).unwrap();
    });
}

#[test]
fn a_handle_outlives_its_connection_and_says_so() {
    let app = app();
    let handle = app.databases.project("one").unwrap().handle();
    assert_eq!(lanes(&handle.connection().unwrap()), 7);
    app.databases.close_project("one");
    assert_eq!(handle.connection().err(), Some(ConnectionClosed));
    assert_eq!(
        ConnectionClosed.to_string(),
        "The database connection is not open"
    );
}

#[test]
fn a_file_that_is_no_database_is_told_once_and_tried_again() {
    let app = app();
    fs::create_dir_all(app.databases.paths().projects_dir()).unwrap();
    let broken = "not a database, only a long enough line of text".repeat(40);
    let global = app.databases.paths().global_database();
    fs::write(&global, &broken).unwrap();
    fs::write(app.project_file("one"), &broken).unwrap();
    assert!(app.databases.global().is_err());
    assert!(app.databases.project("one").is_err());
    assert_eq!(app.failures(), ["global pragma", "project pragma"]);

    let when_needed = app.databases.global_when_needed();
    assert!(matches!(
        when_needed.connection(),
        Err(RepositoryError::Open(_))
    ));
    fs::remove_file(&global).unwrap();
    let count: i64 = when_needed
        .connection()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM projects", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn a_damaged_project_leaves_the_others_open() {
    let app = app();
    for id in ["cut", "healthy"] {
        drop(app.databases.project(id).unwrap());
    }
    app.databases.close_all();
    let line = "not a database, only a long enough line of text";
    fs::write(app.project_file("text"), line.repeat(40)).unwrap();
    let cut = fs::OpenOptions::new()
        .write(true)
        .open(app.project_file("cut"))
        .unwrap();
    cut.set_len(5_000).unwrap();
    drop(cut);
    // A service that asks again and again takes nothing from the others.
    for _ in 0..3 {
        assert!(app.databases.project("cut").is_err());
        assert!(app.databases.project("text").is_err());
        assert_eq!(lanes(&app.databases.project("healthy").unwrap()), 7);
    }
    assert_eq!(app.databases.open_project_ids(), ["healthy"]);
}

#[test]
fn a_folder_that_cannot_be_made_is_no_open_failure() {
    let app = app();
    fs::write(app.folder.path().join("data"), "in the way").unwrap();
    assert!(matches!(app.databases.global(), Err(OpenError::Folder(_))));
    assert!(matches!(
        app.databases.project("one"),
        Err(OpenError::Folder(_))
    ));
    assert!(app.failures().is_empty());
}

#[test]
fn an_initializer_sees_each_project_once_and_can_refuse_it() {
    let app = app();
    let refuse = Arc::new(AtomicBool::new(true));
    let refuses = Arc::clone(&refuse);
    app.databases
        .set_project_initializer(Arc::new(move |connection: &Connection| {
            connection.execute_batch("CREATE TEMP TABLE initialized (id)")?;
            if refuses.load(Ordering::Relaxed) {
                return Err("no extension".into());
            }
            Ok(())
        }));
    let refused = app.databases.project("one").err().unwrap();
    assert_eq!(refused.to_string(), "no extension");
    assert_eq!(app.failures(), ["project initialize"]);
    assert!(app.databases.open_project_ids().is_empty());
    // The refused connection is closed.
    fs::remove_file(app.project_file("one")).unwrap();

    refuse.store(false, Ordering::Relaxed);
    drop(app.databases.project("one").unwrap());
    // A second run would fail, because the table is there.
    drop(app.databases.project("one").unwrap());
}

#[test]
fn the_checkpoint_reaches_open_and_later_connections() {
    let app = app();
    assert_eq!(checkpoint(&app.databases.project("one").unwrap()), 1000);
    app.databases.set_wal_auto_checkpoint(Some(0));
    assert_eq!(checkpoint(&app.databases.project("one").unwrap()), 0);
    assert_eq!(checkpoint(&app.databases.project("two").unwrap()), 0);
    app.databases.set_wal_auto_checkpoint(None);
    assert_eq!(checkpoint(&app.databases.project("two").unwrap()), 1000);
}

#[test]
fn a_guest_makes_nothing() {
    let app = app();
    let guest = databases(app.folder.path(), ProjectAccess::Guest);
    assert!(guest.project("one").is_err());
    assert!(!app.folder.path().join("data").exists());
    drop(app.databases.project("one").unwrap());
    assert_eq!(lanes(&guest.project("one").unwrap()), 7);
}

#[test]
fn only_a_project_with_a_file_is_opened_for_a_stored_id() {
    let app = app();
    for id in ["gone", "../index", ""] {
        assert!(
            app.databases.existing_project(id).unwrap().is_none(),
            "{id}"
        );
        let peeked = app
            .databases
            .peek_project(id, |_| Ok::<_, rusqlite::Error>(1));
        assert_eq!(peeked.unwrap(), None, "{id}");
    }
    assert!(!app.folder.path().join("data").exists());

    drop(app.databases.project("one").unwrap());
    assert!(app.databases.existing_project("one").unwrap().is_some());
    app.databases.close_project("one");
    assert!(app.databases.existing_project("one").unwrap().is_some());
    assert_eq!(app.databases.open_project_ids(), ["one"]);
}

#[test]
fn a_peek_reads_the_file_as_it_is_and_closes_it() {
    let app = app();
    app.databases
        .project("one")
        .unwrap()
        .execute_batch("DROP TABLE task_issue_links")
        .unwrap();
    app.databases.close_project("one");
    let read = |connection: &Connection| {
        connection.query_row("PRAGMA busy_timeout", [], |row| row.get::<_, i64>(0))
    };
    assert_eq!(app.databases.peek_project("one", read).unwrap(), Some(100));
    let failed = app.databases.peek_project("one", |_| {
        Err::<(), _>(rusqlite::Error::QueryReturnedNoRows)
    });
    assert!(failed.is_err());
    assert!(app.databases.open_project_ids().is_empty());
    let file = app.project_file("one");
    assert!(!file.with_file_name("one.db-wal").exists());
    fs::remove_file(file).unwrap();
}

/// The projects folder could be a link that leads to the daily app's.
#[test]
fn a_peek_follows_no_link() {
    let (app, elsewhere) = (app(), app());
    drop(elsewhere.databases.project("one").unwrap());
    let projects = app.databases.paths().projects_dir();
    fs::create_dir_all(app.databases.paths().config_dir()).unwrap();
    link_folder(&elsewhere.databases.paths().projects_dir(), &projects);
    assert!(app.project_file("one").exists());
    let peeked = app
        .databases
        .peek_project("one", |_| Ok::<_, rusqlite::Error>(1));
    assert_eq!(peeked.unwrap(), None);
    assert!(app.databases.existing_project("one").unwrap().is_none());
}

#[cfg(windows)]
fn link_folder(target: &Path, link: &Path) {
    junction::create(target, link).unwrap();
}

#[cfg(unix)]
fn link_folder(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[test]
fn a_lock_counts_only_on_a_project_that_is_open_here() {
    let app = app();
    for id in ["one", "two"] {
        drop(app.databases.project(id).unwrap());
    }
    let other = Connection::open(app.project_file("two")).unwrap();
    assert!(!app.databases.another_connection_holds_write_lock().unwrap());
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(app.databases.another_connection_holds_write_lock().unwrap());
    app.databases.close_project("two");
    assert!(!app.databases.another_connection_holds_write_lock().unwrap());
}

/// Windows with a name, and what the dialog did to them. `presses` are the answers of the user.
#[derive(Clone, Default)]
struct Windows(Arc<WindowsState>);

#[derive(Default)]
struct WindowsState {
    all: Vec<&'static str>,
    destroyed: Mutex<Vec<&'static str>>,
    hidden: Vec<&'static str>,
    presses: Mutex<VecDeque<Option<usize>>>,
    shown: Mutex<Vec<(Option<&'static str>, MessageBox)>>,
    asked: Mutex<Vec<String>>,
}

impl DialogWindows for Windows {
    type Window = &'static str;

    fn all(&self) -> Vec<&'static str> {
        self.0.all.clone()
    }

    fn is_destroyed(&self, window: &&'static str) -> bool {
        self.0.destroyed.lock().unwrap().contains(window)
    }

    fn is_visible(&self, window: &&'static str) -> bool {
        !self.0.hidden.contains(window)
    }

    async fn show_message_box(
        &self,
        parent: Option<&&'static str>,
        message: MessageBox,
    ) -> Result<usize, Box<dyn Error + Send + Sync>> {
        self.0
            .shown
            .lock()
            .unwrap()
            .push((parent.copied(), message));
        tokio::task::yield_now().await;
        let press = self.0.presses.lock().unwrap().pop_front().unwrap();
        press.ok_or_else(|| io::Error::other("no display").into())
    }

    fn send_project_list_changed(&self, window: &&'static str) {
        self.0.asked.lock().unwrap().push(format!("list {window}"));
    }

    fn quit(&self) {
        self.0.asked.lock().unwrap().push("quit".to_owned());
    }
}

#[derive(Default)]
struct Outside(Mutex<Vec<String>>);

impl ErrorReports for Outside {
    fn report(&self, source: &'static str, error: &CaughtError, tags: ReportTags, _: ReportLevel) {
        let line = format!("{source} {} {}", tags["stage"], error.message);
        self.0.lock().unwrap().push(line);
    }

    fn send(&self, _: HandledReport) {}
}

impl ShutdownState for Outside {
    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct Screen {
    app: App,
    windows: Windows,
    reports: Arc<Outside>,
    soft: Arc<SoftDatabase>,
    dialog: Arc<GlobalDatabaseDialog<Windows>>,
}

/// The app with a global database that is no database.
fn screen(windows: WindowsState, suppressed: bool) -> Screen {
    let app = app();
    fs::create_dir_all(app.databases.paths().config_dir()).unwrap();
    fs::write(
        app.databases.paths().global_database(),
        "not a database, only a long enough line of text".repeat(40),
    )
    .unwrap();
    let windows = Windows(Arc::new(windows));
    let reports = Arc::new(Outside::default());
    let soft = Arc::new(SoftDatabase::new(reports.clone(), reports.clone()));
    let dialog = GlobalDatabaseDialog::new(
        Arc::clone(&app.databases),
        Arc::clone(&soft),
        windows.clone(),
        suppressed,
    );
    Screen {
        app,
        windows,
        reports,
        soft,
        dialog,
    }
}

fn presses(answers: &[Option<usize>]) -> Mutex<VecDeque<Option<usize>>> {
    Mutex::new(answers.iter().copied().collect())
}

const RETRY: Option<usize> = Some(0);
const QUIT: Option<usize> = Some(1);

impl Screen {
    fn repair(&self) {
        fs::remove_file(self.app.databases.paths().global_database()).unwrap();
    }

    fn shown(&self) -> Vec<(Option<&'static str>, MessageBox)> {
        self.windows.0.shown.lock().unwrap().clone()
    }

    fn asked(&self) -> Vec<String> {
        self.windows.0.asked.lock().unwrap().clone()
    }

    async fn notify(&self, parent: Option<&'static str>) {
        let error = self.app.databases.global().err().unwrap();
        if let Some(work) = self
            .dialog
            .notify_unavailable(&error, "project:list", parent)
        {
            tokio::spawn(work).await.unwrap();
        }
    }
}

#[tokio::test]
async fn a_start_asks_until_the_database_opens_or_the_user_quits() {
    let screen = screen(
        WindowsState {
            presses: presses(&[RETRY, QUIT]),
            ..WindowsState::default()
        },
        false,
    );
    assert!(screen.dialog.ensure_readable().await.is_err());
    let shown = screen.shown();
    assert_eq!(shown.len(), 2);
    let file = screen.app.databases.paths().global_database();
    assert_eq!(
        shown[0],
        (
            None,
            MessageBox {
                title: "Kangentic",
                message: "Kangentic can't read its database".to_owned(),
                detail: format!(
                    "{}\n\nfile is not a database (SQLITE_NOTADB)\n\nThis usually means another program is holding the file: an antivirus scan, a OneDrive or Dropbox sync, or a failing drive.",
                    file.display()
                ),
                buttons: vec!["Retry".to_owned(), "Quit".to_owned()],
                default_button: 0,
                cancel_button: 1,
            }
        )
    );
    screen.repair();
    assert!(screen.dialog.ensure_readable().await.is_ok());
    assert_eq!(screen.shown().len(), 2);
    assert!(screen.asked().is_empty());
}

#[tokio::test]
async fn a_page_that_reads_while_the_start_asks_brings_no_second_dialog() {
    let screen = screen(
        WindowsState {
            all: vec!["main"],
            presses: presses(&[QUIT, QUIT]),
            ..WindowsState::default()
        },
        false,
    );
    assert!(screen.dialog.ensure_readable().await.is_err());
    // The app is on its way out.
    screen.notify(Some("main")).await;
    assert_eq!(screen.shown().len(), 1);

    let broken = fs::read(screen.app.databases.paths().global_database()).unwrap();
    screen.repair();
    screen.dialog.ensure_readable().await.unwrap();
    // A failure after a good start speaks again.
    screen.app.databases.reset_global();
    fs::write(screen.app.databases.paths().global_database(), broken).unwrap();
    screen.notify(Some("main")).await;
    assert_eq!(screen.shown().len(), 2);
}

#[tokio::test]
async fn a_folder_that_cannot_be_made_is_named_in_its_own_words() {
    let screen = screen(
        WindowsState {
            presses: presses(&[QUIT]),
            ..WindowsState::default()
        },
        false,
    );
    let folder = screen.app.databases.paths().config_dir().to_path_buf();
    fs::remove_dir_all(&folder).unwrap();
    fs::write(&folder, "in the way").unwrap();
    let error = screen.dialog.ensure_readable().await.unwrap_err();
    assert!(matches!(error.downcast_ref(), Some(OpenError::Folder(_))));
    let (_, message) = screen.shown().remove(0);
    assert_eq!(message.message, "Kangentic can't create its data folder");
    let detail: Vec<&str> = message.detail.lines().collect();
    assert_eq!(detail.len(), 3, "{detail:?}");
    assert_eq!(detail[0], folder.to_string_lossy());
    assert!(detail[2].contains(", mkdir '"), "{detail:?}");
}

#[tokio::test]
async fn a_failed_read_shows_one_dialog_until_a_retry_works() {
    let screen = screen(
        WindowsState {
            all: vec!["browser", "gone", "main", "other"],
            hidden: vec!["browser"],
            destroyed: Mutex::new(vec!["gone"]),
            presses: presses(&[RETRY, RETRY]),
            ..WindowsState::default()
        },
        false,
    );
    // The retry fails, so the app stays as it is and asks no more.
    screen.notify(None).await;
    screen.notify(None).await;
    assert_eq!(screen.shown().len(), 1);
    assert_eq!(screen.shown()[0].0, Some("main"));
    assert!(screen.asked().is_empty() && screen.reports.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_retry_that_works_loads_the_list_again_and_lets_the_next_failure_speak() {
    let screen = screen(
        WindowsState {
            all: vec!["main"],
            presses: presses(&[RETRY, QUIT]),
            ..WindowsState::default()
        },
        false,
    );
    let error = io::Error::other("locked");
    let work = screen
        .dialog
        .notify_unavailable(&error, "project:list", Some("other"));
    // The same failure again while the dialog is open.
    assert!(
        screen
            .dialog
            .notify_unavailable(&error, "project:list", None)
            .is_none()
    );
    screen.repair();
    work.unwrap().await;
    assert_eq!(screen.shown()[0].0, Some("other"));
    assert_eq!(screen.asked(), ["list other"]);

    let next = screen
        .dialog
        .notify_unavailable(&error, "project:list", None);
    next.unwrap().await;
    assert_eq!(screen.asked(), ["list other", "quit"]);
}

#[tokio::test]
async fn a_dialog_that_cannot_be_shown_is_reported() {
    let screen = screen(
        WindowsState {
            presses: presses(&[None, None]),
            ..WindowsState::default()
        },
        false,
    );
    screen.notify(Some("main")).await;
    assert_eq!(
        *screen.reports.0.lock().unwrap(),
        ["db dialog_show no display"]
    );
    assert!(screen.asked().is_empty());
    let error = screen.dialog.ensure_readable().await.unwrap_err();
    assert_eq!(error.to_string(), "no display");
}

#[tokio::test]
async fn the_apps_own_tests_see_no_dialog() {
    let screen = screen(WindowsState::default(), true);
    assert!(screen.dialog.ensure_readable().await.is_err());
    screen.notify(None).await;
    assert!(screen.shown().is_empty());
}

/// How the app joins the two: a failed list of projects opens the dialog, with the database's own words in it.
#[tokio::test]
async fn a_read_that_fails_softly_opens_the_dialog() {
    let screen = screen(
        WindowsState {
            all: vec!["main"],
            presses: presses(&[QUIT]),
            ..WindowsState::default()
        },
        false,
    );
    let (sender, receiver) = mpsc::channel();
    let dialog = Arc::clone(&screen.dialog);
    screen
        .soft
        .set_failure_notifier(Arc::new(move |error, operation| {
            if let Some(work) = dialog.notify_unavailable(error, operation, None) {
                sender.send(tokio::spawn(work)).unwrap();
            }
        }));
    let options = SoftlyOptions {
        notify: true,
        ..SoftlyOptions::default()
    };
    let read = || screen.app.databases.global().map(|_| 1);
    assert_eq!(screen.soft.softly("project:list", 0, read, options), 0);
    receiver.recv().unwrap().await.unwrap();
    let shown = screen.shown();
    assert!(
        shown[0]
            .1
            .detail
            .contains("file is not a database (SQLITE_NOTADB)")
    );
    assert_eq!(screen.asked(), ["quit"]);
    assert!(screen.reports.0.lock().unwrap().is_empty());
}
