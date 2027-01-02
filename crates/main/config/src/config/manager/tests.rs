//! The recordings hold what is read and written. The rest follows the original's `config-manager.test.ts`.

use super::*;
use crate::config::{LaunchEnvironment, app_config};
use crate::disk::{DiskError, LocalDisk, Syscall};
use crate::fakes::{Reports, SlowDisk};
use crate::outside::Later;
use kangentic_port_fixtures::{Case, load};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};

const GLOBAL: &str = "/data/config.json";
const PROJECT: &str = "/data/test-projects/one/.kangentic/config.json";

/// The real disk, which counts the reads.
#[derive(Default)]
struct CountedDisk {
    reads: Mutex<Vec<PathBuf>>,
    slow: SlowDisk,
}

impl Disk for CountedDisk {
    fn exists(&self, path: &Path) -> bool {
        LocalDisk.exists(path)
    }
    fn is_link(&self, path: &Path) -> bool {
        LocalDisk.is_link(path)
    }
    fn create_folder(&self, path: &Path) -> io::Result<()> {
        LocalDisk.create_folder(path)
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.reads.lock().unwrap().push(path.to_path_buf());
        let content = LocalDisk.read(path);
        self.slow.wait();
        content
    }
    fn write(&self, path: &Path, content: &[u8]) -> Result<(), DiskError> {
        LocalDisk.write(path, content)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        LocalDisk.rename(from, to)
    }
    fn stamp(&self, path: &Path) -> io::Result<FileStamp> {
        LocalDisk.stamp(path)
    }
}

struct Writer {
    slow: SlowDisk,
    refuses: AtomicBool,
    writes: AtomicUsize,
    notices: Arc<WriteFailureNotices>,
}

impl SafeWrite for Writer {
    fn write_json(&self, path: &Path, value: &Value, source: &'static str) -> bool {
        self.writes.fetch_add(1, Ordering::Relaxed);
        self.slow.wait();
        let written = if self.refuses.load(Ordering::Relaxed) {
            Err(io::ErrorKind::PermissionDenied.into())
        } else {
            fs::create_dir_all(path.parent().unwrap())
                .and_then(|()| fs::write(path, format!("{}\n", stringify_pretty(value))))
        };
        match written {
            Ok(()) => self.notices.worked(source),
            Err(source_error) => {
                let error = DiskError {
                    syscall: Syscall::Rename,
                    path: path.to_path_buf(),
                    target: None,
                    source: source_error,
                };
                self.notices.failed(&error, source, ReportTags::new());
                return false;
            }
        }
        true
    }
}

/// Reads that stay open until the test ends them.
struct Reads {
    holds: AtomicBool,
    started: AtomicUsize,
    /// The system's number of what a read fails with, 0 for none.
    fails: AtomicI32,
    open: watch::Sender<Option<PathBuf>>,
}

impl Reads {
    fn until_closed(&self) -> Later<()> {
        let mut open = self.open.subscribe();
        Box::pin(async move {
            let _ = open.wait_for(Option::is_none).await;
        })
    }
}

impl OpenReads for Reads {
    fn read_tracked(&self, path: &Path) -> Later<io::Result<Vec<u8>>> {
        let content = match self.fails.load(Ordering::Relaxed) {
            0 => fs::read(path),
            number => Err(io::Error::from_raw_os_error(number)),
        };
        if !self.holds.load(Ordering::Relaxed) {
            self.started.fetch_add(1, Ordering::Relaxed);
            return Box::pin(async move { content });
        }
        self.open.send_replace(Some(path.to_path_buf()));
        self.started.fetch_add(1, Ordering::Relaxed);
        let closed = self.until_closed();
        Box::pin(async move {
            closed.await;
            content
        })
    }

    fn is_rename_blocked(&self, path: &Path) -> bool {
        self.open.borrow().as_deref() == Some(path)
    }

    fn blocking_rename(&self, path: &Path) -> Option<Later<()>> {
        self.is_rename_blocked(path).then(|| self.until_closed())
    }
}

struct App {
    settings: ConfigManager,
    paths: AppPaths,
    project: PathBuf,
    disk: Arc<CountedDisk>,
    writer: Arc<Writer>,
    reads: Arc<Reads>,
    reports: Arc<Reports>,
    later: Arc<Mutex<Duration>>,
    root: tempfile::TempDir,
}

fn app(platform: &'static str) -> App {
    let root = tempfile::tempdir().unwrap();
    let text = |name: &str| Some(root.path().join(name).to_string_lossy().into_owned());
    let environment = LaunchEnvironment {
        data_dir: text("data"),
        app_data: text("settings"),
        home: text("home").unwrap(),
        ..LaunchEnvironment::default()
    };
    let paths = AppPaths::new(&environment).unwrap();
    let reports = Arc::new(Reports::default());
    let notices = Arc::new(WriteFailureNotices::new(reports.clone()));
    let disk = Arc::new(CountedDisk::default());
    let writer = Arc::new(Writer {
        slow: SlowDisk::default(),
        refuses: AtomicBool::default(),
        writes: AtomicUsize::default(),
        notices: Arc::clone(&notices),
    });
    let reads = Arc::new(Reads {
        holds: AtomicBool::default(),
        started: AtomicUsize::default(),
        fails: AtomicI32::default(),
        open: watch::channel(None).0,
    });
    let later = Arc::new(Mutex::new(Duration::ZERO));
    let (start, passed) = (Instant::now(), Arc::clone(&later));
    let outside = SettingsOutside {
        disk: disk.clone(),
        writer: writer.clone(),
        open_reads: reads.clone(),
        notices,
        now: Arc::new(move || start + *passed.lock().unwrap()),
        timer: Arc::new(|_, _| {}),
        platform,
        runtime: Handle::current(),
    };
    App {
        settings: ConfigManager::new(paths.clone(), outside),
        project: paths.config_dir().join("test-projects").join("one"),
        paths,
        disk,
        writer,
        reads,
        reports,
        later,
        root,
    }
}

impl App {
    fn write(&self, project: &Path, content: &str) {
        fs::create_dir_all(config_folder(project)).unwrap();
        fs::write(config_file(project), content).unwrap();
    }

    fn place(&self, case: &Case) {
        for (name, content) in case.files() {
            let file = self.real(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
    }

    fn real(&self, recorded: &str) -> PathBuf {
        match recorded {
            GLOBAL => self.paths.config_file(),
            _ => config_file(&self.project),
        }
    }

    fn left(&self) -> BTreeMap<String, String> {
        [GLOBAL, PROJECT]
            .into_iter()
            .filter_map(|name| Some((name.to_owned(), fs::read_to_string(self.real(name)).ok()?)))
            .collect()
    }

    /// The theme that holds in the project.
    fn theme(&self) -> String {
        let effective = self.settings.effective_config(Some(&self.project));
        effective["theme"].as_str().unwrap().to_owned()
    }

    fn theme_on_disk(&self) -> String {
        let content = fs::read(config_file(&self.project)).unwrap();
        values::parse(&content).unwrap()["theme"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// The theme in the app's own file.
    fn own_theme_on_disk(&self) -> String {
        let content = fs::read(self.paths.config_file()).unwrap();
        values::parse(&content).unwrap()["theme"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn save_theme(&self, theme: &str) -> bool {
        self.settings
            .save_project_overrides(&self.project, themed(theme))
    }

    /// More than a second goes by, and the settings are asked for.
    fn a_second_later(&self) {
        *self.later.lock().unwrap() += Duration::from_millis(1001);
        let _ = self.settings.effective_config(Some(&self.project));
    }

    /// Waits until `done`, letting the background work run.
    async fn until(&self, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "the background work did not end");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    /// A second goes by, with the check in the background it starts.
    async fn checked(&self) {
        self.a_second_later();
        self.until(|| {
            let turn = self.settings.inner.turn.lock();
            turn.borrow()
                .projects
                .values()
                .all(|known| !known.is_checking)
        })
        .await;
    }

    /// A project whose changed file is being read again, until [`App::close_read`].
    async fn with_open_read(&self) {
        self.write(&self.project, r#"{ "theme": "forest" }"#);
        assert_eq!(self.theme(), "forest");
        self.reads.holds.store(true, Ordering::Relaxed);
        self.write(&self.project, r#"{ "theme": "clay", "changed": true }"#);
        self.a_second_later();
        self.until(|| self.read_count() == 1).await;
    }

    async fn close_read(&self) {
        self.reads.holds.store(false, Ordering::Relaxed);
        self.reads.open.send_replace(None);
        self.until(|| {
            let turn = self.settings.inner.turn.lock();
            let state = turn.borrow();
            state.queued.is_empty() && state.projects.values().all(|known| !known.is_checking)
        })
        .await;
    }

    fn read_count(&self) -> usize {
        self.reads.started.load(Ordering::Relaxed)
    }
}

fn themed(theme: &str) -> Values {
    values::members(json!({ "theme": theme })).unwrap()
}

#[tokio::test]
async fn loads_what_the_original_loads_and_writes_the_same_file() {
    for (recording, platform) in [
        ("settings-load-windows", "win32"),
        ("settings-load-macos", "darwin"),
        ("settings-load-linux", "linux"),
    ] {
        for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
            let app = app(platform);
            app.place(&case);
            case.assert_returns(&*app.settings.load());
            case.assert_files(&app.left());
        }
    }
}

#[tokio::test]
async fn saves_what_the_original_saves() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "settings-save") {
        let app = app("linux");
        app.place(&case);
        let changes: Vec<Values> = case.argument(1);
        let saved: Vec<bool> = changes
            .iter()
            .map(|changes| app.settings.save(changes))
            .collect();
        case.assert_returns(&json!([saved, *app.settings.load()]));
        case.assert_files(&app.left());
    }
}

#[tokio::test]
async fn a_project_changes_the_settings_as_in_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "project-settings") {
        let app = app("linux");
        app.place(&case);
        case.assert_returns(&json!([
            app.settings.load_project_overrides(&app.project),
            *app.settings.effective_config(Some(&app.project)),
            app.settings.project_overridable_defaults(),
        ]));
        case.assert_files(&app.left());
    }
    for case in load(env!("CARGO_MANIFEST_DIR"), "project-settings-save") {
        let app = app("linux");
        app.place(&case);
        let _ = app.settings.effective_config(Some(&app.project));
        case.assert_returns(&json!([
            app.settings
                .save_project_overrides(&app.project, case.argument(2)),
            *app.settings.effective_config(Some(&app.project)),
            app.settings.load_project_overrides(&app.project),
        ]));
        case.assert_files(&app.left());
    }
}

#[tokio::test]
async fn git_settings_that_were_broken_by_hand_give_no_worktree() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "broken-git-settings") {
        let app = app("linux");
        app.place(&case);
        let git = app_config(&app.settings.effective_config(Some(&app.project))).git;
        case.assert_returns(&json!({
            "worktreesEnabled": git.worktrees_enabled,
            "autoCleanup": git.auto_cleanup,
            "autoFetch": git.auto_fetch,
            "prAutoRefresh": git.pr_auto_refresh,
            "prBypassCountsAsReady": git.pr_bypass_counts_as_ready,
            "defaultBaseBranch": git.default_base_branch,
            "copyFiles": git.copy_files,
        }));
    }
}

#[tokio::test]
async fn a_change_of_the_apps_settings_reaches_a_project_that_was_asked_before() {
    let app = app("linux");
    app.write(&app.project, r#"{ "theme": "forest" }"#);
    let shown = || {
        let effective = app.settings.effective_config(Some(&app.project));
        (
            effective["theme"].clone(),
            effective["sidebar"]["width"].clone(),
        )
    };
    assert_ne!(shown().1, json!(300));
    let wider = values::members(json!({ "sidebar": { "width": 300 } })).unwrap();
    assert!(app.settings.save(&wider));
    assert_eq!(shown(), (json!("forest"), json!(300)));
}

/// 0.74.0 let 8 agents run at once, and wrote that number into the file with any other setting.
#[tokio::test]
async fn a_saved_number_of_agents_stays_and_only_a_new_file_gets_the_new_default() {
    let limit = |app: &App| {
        let effective = app.settings.effective_config(None);
        effective["agent"]["maxConcurrentSessions"].clone()
    };
    let new = app("linux");
    assert_eq!(limit(&new), json!(16));

    let older = app("linux");
    let file = older.paths.config_file();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, r#"{ "agent": { "maxConcurrentSessions": 8 } }"#).unwrap();
    assert_eq!(limit(&older), json!(8));
    let wider = values::members(json!({ "sidebar": { "width": 300 } })).unwrap();
    assert!(older.settings.save(&wider));
    let written = values::parse(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(written["agent"]["maxConcurrentSessions"], json!(8));
}

#[tokio::test]
async fn a_data_folder_that_cannot_be_made_is_told_and_the_settings_still_hold() {
    let app = app("linux");
    fs::write(app.paths.config_dir(), "in the way").unwrap();
    assert_eq!(
        app.settings.load()["theme"],
        platform_defaults("linux")["theme"]
    );
    assert!(!app.settings.save(&themed("ember")));
    assert_eq!(app.settings.load()["theme"], "ember");
    let sources: Vec<String> = {
        let sent = app.reports.sent.lock().unwrap();
        sent.iter()
            .map(|report| report.tags["source"].clone())
            .collect()
    };
    assert_eq!(sources, ["config_dirs", "config"]);

    fs::remove_file(app.paths.config_dir()).unwrap();
    let sidebar = values::members(json!({ "sidebar": { "width": 300 } })).unwrap();
    assert!(app.settings.save(&sidebar));
    let saved = values::parse(&fs::read(app.paths.config_file()).unwrap()).unwrap();
    assert_eq!(
        (&saved["theme"], &saved["sidebar"]["width"]),
        (&json!("ember"), &json!(300))
    );
}

#[tokio::test]
async fn a_projects_file_is_read_once_for_many_questions() {
    let app = app("linux");
    app.write(&app.project, r#"{ "theme": "forest" }"#);
    for _ in 0..5 {
        assert_eq!(app.theme(), "forest");
    }
    let file = config_file(&app.project);
    let reads = app
        .disk
        .reads
        .lock()
        .unwrap()
        .iter()
        .filter(|read| **read == file)
        .count();
    assert_eq!(reads, 1);
}

#[tokio::test]
async fn a_change_by_another_program_is_seen_after_a_second() {
    let app = app("linux");
    app.write(&app.project, r#"{ "theme": "forest" }"#);
    assert_eq!(app.theme(), "forest");
    app.checked().await;
    assert_eq!(app.read_count(), 0, "the file did not change");

    app.write(&app.project, r#"{ "theme": "ember" }"#);
    assert_eq!(app.theme(), "forest");
    app.checked().await;
    assert_eq!((app.theme().as_str(), app.read_count()), ("ember", 1));

    app.write(&app.project, r#"{ "theme": "sk"#);
    app.checked().await;
    assert_eq!(
        app.theme(),
        "ember",
        "a file that is being typed changes nothing"
    );

    app.write(&app.project, "[1,2]");
    app.checked().await;
    let global = app.settings.load()["theme"].as_str().unwrap().to_owned();
    assert_eq!(app.theme(), global);

    assert!(app.save_theme("sky"));
    let reads = app.read_count();
    app.checked().await;
    assert_eq!(app.read_count(), reads, "its own save is no change");
    fs::remove_file(config_file(&app.project)).unwrap();
    app.checked().await;
    assert_eq!(app.theme(), global);
}

#[tokio::test]
async fn a_file_that_cannot_be_read_again_keeps_its_settings() {
    // Another program has it, and a network share that does not answer (ERROR_BAD_NETPATH of Windows).
    for number in [5, 53] {
        let app = app("linux");
        app.write(&app.project, r#"{ "theme": "forest" }"#);
        assert_eq!(app.theme(), "forest");
        app.reads.fails.store(number, Ordering::Relaxed);
        app.write(&app.project, r#"{ "theme": "ember", "more": 1 }"#);
        app.checked().await;
        assert_eq!((app.theme().as_str(), app.read_count()), ("forest", 1));
    }
}

#[tokio::test]
async fn a_question_is_answered_from_the_last_read_of_the_file() {
    let app = app("linux");
    app.write(&app.project, r#"{ "theme": "forest" }"#);
    assert_eq!(app.theme(), "forest");
    app.write(&app.project, r#"{ "theme": "ember" }"#);
    let read = app.settings.load_project_overrides(&app.project);
    assert_eq!(read, Some(themed("ember")));
    assert_eq!(app.theme(), "ember");
}

#[tokio::test]
async fn saves_behind_an_open_read_are_written_once_with_the_newest() {
    let app = app("win32");
    app.with_open_read().await;
    let before = app.writer.writes.load(Ordering::Relaxed);
    assert!(app.save_theme("ember"));
    assert!(app.save_theme("sky"));
    assert_eq!(app.theme(), "sky");
    assert_eq!(
        app.settings.load_project_overrides(&app.project),
        Some(themed("sky"))
    );
    assert_eq!(app.writer.writes.load(Ordering::Relaxed), before);

    let settings = app.settings.clone();
    let project = app.project.clone();
    let written = tokio::spawn(async move { settings.project_overrides_written(&project).await });
    tokio::task::yield_now().await;
    app.close_read().await;
    assert!(written.await.unwrap());
    assert_eq!(app.writer.writes.load(Ordering::Relaxed), before + 1);
    assert_eq!(
        (app.theme_on_disk().as_str(), app.theme().as_str()),
        ("sky", "sky")
    );
    assert!(app.settings.project_overrides_written(&app.project).await);
}

#[tokio::test]
async fn saves_that_nobody_waits_for_are_written_once_after_the_read_with_the_newest() {
    let app = app("win32");
    app.with_open_read().await;
    let before = app.writer.writes.load(Ordering::Relaxed);
    for theme in ["ember", "sky"] {
        app.settings
            .save_project_overrides_later(&app.project, themed(theme));
    }
    assert_eq!(app.theme(), "sky");
    app.close_read().await;
    assert!(app.settings.project_overrides_written(&app.project).await);
    assert_eq!(app.writer.writes.load(Ordering::Relaxed), before + 1);
    assert_eq!(app.theme_on_disk(), "sky");
}

#[tokio::test]
async fn a_file_that_was_only_touched_is_read_once_more_and_then_left() {
    let app = app("linux");
    app.write(&app.project, r#"{ "theme": "forest" }"#);
    assert_eq!(app.theme(), "forest");
    let before = std::time::SystemTime::now() - Duration::from_secs(60);
    fs::File::options()
        .write(true)
        .open(config_file(&app.project))
        .unwrap()
        .set_modified(before)
        .unwrap();
    app.checked().await;
    app.checked().await;
    assert_eq!((app.theme().as_str(), app.read_count()), ("forest", 1));
}

#[tokio::test]
async fn a_waiting_save_that_fails_is_told_and_still_holds() {
    let app = app("win32");
    app.with_open_read().await;
    assert!(app.save_theme("ember"));
    app.writer.refuses.store(true, Ordering::Relaxed);
    app.close_read().await;
    assert!(!app.settings.project_overrides_written(&app.project).await);
    assert_eq!(
        (app.theme_on_disk().as_str(), app.theme().as_str()),
        ("clay", "ember")
    );
    assert_eq!(app.reports.sent.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_removed_project_does_not_come_back() {
    let app = app("win32");
    app.with_open_read().await;
    app.save_theme("ember");
    fs::remove_dir_all(config_folder(&app.project)).unwrap();
    app.settings.flush_unwritten_project_overrides();
    app.close_read().await;
    assert!(!app.settings.project_overrides_written(&app.project).await);
    app.settings.flush_unwritten_project_overrides();
    assert!(!config_folder(&app.project).exists());
}

#[tokio::test]
async fn a_quit_writes_over_a_file_that_is_being_read() {
    let app = app("win32");
    app.with_open_read().await;
    let before = app.writer.writes.load(Ordering::Relaxed);
    app.save_theme("ember");
    app.settings.flush_unwritten_project_overrides();
    assert_eq!(app.theme_on_disk(), "ember");
    app.close_read().await;
    assert_eq!(app.writer.writes.load(Ordering::Relaxed), before);
    assert_eq!(
        (app.theme_on_disk().as_str(), app.theme().as_str()),
        ("ember", "ember")
    );
}

#[tokio::test]
async fn a_quit_that_cannot_write_one_project_writes_the_next() {
    let app = app("win32");
    app.with_open_read().await;
    app.save_theme("ember");
    app.writer.refuses.store(true, Ordering::Relaxed);
    let other = app.paths.config_dir().join("test-projects").join("two");
    fs::create_dir_all(config_folder(&other)).unwrap();
    assert!(!app.settings.save_project_overrides(&other, themed("sky")));
    app.writer.refuses.store(false, Ordering::Relaxed);
    app.reports.sent.lock().unwrap().clear();
    app.writer.notices.worked(PROJECT_SOURCE);
    // A folder in the file's place, so the write fails.
    fs::remove_file(config_file(&app.project)).unwrap();
    fs::create_dir(config_file(&app.project)).unwrap();

    app.settings.flush_unwritten_project_overrides();
    {
        let sent = app.reports.sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].tags["source"], PROJECT_SOURCE);
    }
    assert_eq!(app.theme(), "ember");
    let written = values::parse(&fs::read(config_file(&other)).unwrap());
    assert_eq!(written, Some(json!({ "theme": "sky" })));
}

#[tokio::test]
async fn a_save_that_keeps_failing_holds_and_is_written_at_the_quit() {
    let app = app("win32");
    app.write(&app.project, r#"{ "theme": "forest" }"#);
    assert_eq!(app.theme(), "forest");
    app.writer.refuses.store(true, Ordering::Relaxed);
    assert!(!app.save_theme("sky"));
    assert!(!app.save_theme("ember"));
    app.checked().await;
    assert_eq!(
        (app.theme_on_disk().as_str(), app.theme().as_str()),
        ("forest", "ember")
    );
    assert_eq!(
        app.settings.load_project_overrides(&app.project),
        Some(themed("ember"))
    );
    assert!(!app.settings.project_overrides_written(&app.project).await);
    assert_eq!(app.reports.sent.lock().unwrap().len(), 1);

    app.writer.refuses.store(false, Ordering::Relaxed);
    app.settings.flush_unwritten_project_overrides();
    assert_eq!(app.theme_on_disk(), "ember");
    // The check runs again.
    app.write(&app.project, r#"{ "theme": "rust", "note": "by hand" }"#);
    app.checked().await;
    assert_eq!(app.theme(), "rust");
}

#[tokio::test]
async fn a_read_that_a_save_overtook_changes_nothing() {
    let app = app("linux");
    app.with_open_read().await;
    // Off Windows an open read holds up no rename.
    app.reads
        .open
        .send_modify(|open| *open = open.take().map(|path| path.join("elsewhere")));
    assert!(app.save_theme("ember"));
    app.close_read().await;
    assert_eq!(
        (app.theme_on_disk().as_str(), app.theme().as_str()),
        ("ember", "ember")
    );
}

#[tokio::test]
async fn one_check_runs_at_a_time() {
    let app = app("linux");
    app.with_open_read().await;
    app.a_second_later();
    app.a_second_later();
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(app.read_count(), 1);
    app.close_read().await;
    assert_eq!(app.theme(), "clay");
    app.write(&app.project, r#"{ "theme": "sky" }"#);
    app.checked().await;
    assert_eq!((app.theme().as_str(), app.read_count()), ("sky", 2));
}

#[tokio::test]
async fn spellings_of_one_folder_are_one_project() {
    let app = app("linux");
    let project = &app.project;
    let key = project_key(project, "linux");
    assert_eq!(project_key(&project.join(""), "linux"), key);
    assert_eq!(
        project_key(&project.join(".").join("x").join(".."), "linux"),
        key
    );
    let upper = project.with_file_name("ONE");
    assert_ne!(project_key(&upper, "linux"), key);
    assert_eq!(project_key(&upper, "win32"), project_key(project, "win32"));
}

/// The port's own limit: a project outside its test folder is neither read nor written.
#[tokio::test]
async fn a_real_project_is_left_alone() {
    let app = app("linux");
    let real = app.root.path().join("real");
    app.write(&real, r#"{ "theme": "forest" }"#);
    assert_eq!(app.settings.load_project_overrides(&real), None);
    assert!(!app.settings.save_project_overrides(&real, themed("ember")));
    app.settings.flush_unwritten_project_overrides();
    let content = fs::read_to_string(config_file(&real)).unwrap();
    assert_eq!(content, r#"{ "theme": "forest" }"#);
    assert!(!app.disk.reads.lock().unwrap().contains(&config_file(&real)));
}

#[tokio::test]
async fn nobody_waits_for_a_slow_disk_to_read_what_was_saved() {
    let app = app("win32");
    app.write(&app.project, r#"{ "note": "by hand" }"#);
    assert_eq!(app.settings.load()["theme"], "dark");
    let before = app.writer.writes.load(Ordering::Relaxed);
    let slow = app.writer.slow.hold();
    let first = app.settings.save_later(&themed("forest"));
    app.until(|| app.writer.writes.load(Ordering::Relaxed) == before + 1)
        .await;
    let second = app.settings.save_later(&themed("clay"));
    let third = app.settings.save_later(&themed("ember"));
    // Each of these would wait for the disk, were the settings held while they are written.
    assert_eq!(
        (app.settings.load()["theme"].as_str(), app.theme()),
        (Some("ember"), "ember".to_owned())
    );
    app.settings
        .save_project_overrides_later(&app.project, themed("sky"));
    assert_eq!(app.theme(), "sky");
    assert_eq!(
        app.settings.known_project_overrides(&app.project),
        Some(themed("sky"))
    );
    drop(slow);
    assert!(first.await && second.await && third.await);
    assert!(app.settings.project_overrides_written(&app.project).await);
    assert_eq!(
        (app.own_theme_on_disk(), app.theme_on_disk()),
        ("ember".to_owned(), "sky".to_owned())
    );
    // The first, the last with the one before it, and the project's.
    assert_eq!(app.writer.writes.load(Ordering::Relaxed), before + 3);
}

#[tokio::test]
async fn two_changes_of_other_keys_at_once_are_both_in_the_file() {
    let app = app("win32");
    let _ = app.settings.load();
    let before = app.writer.writes.load(Ordering::Relaxed);
    let slow = app.writer.slow.hold();
    let save = |changes: Value| app.settings.save_later(&values::members(changes).unwrap());
    let panel = save(json!({ "contextBar": { "showCost": false } }));
    app.until(|| app.writer.writes.load(Ordering::Relaxed) == before + 1)
        .await;
    let window = save(json!({ "windowBounds": { "x": 1, "y": 2, "width": 900, "height": 700 } }));
    let next = save(json!({ "contextBar": { "showShell": false } }));
    drop(slow);
    assert!(panel.await && window.await && next.await);
    let saved = values::parse(&fs::read(app.paths.config_file()).unwrap()).unwrap();
    assert_eq!(
        [
            &saved["contextBar"]["showCost"],
            &saved["contextBar"]["showShell"],
            &saved["windowBounds"]["width"],
        ],
        [&json!(false), &json!(false), &json!(900)]
    );
}

/// The original reads on its one thread, so its recording cannot say this.
#[tokio::test]
async fn nobody_waits_for_a_slow_disk_to_read_a_projects_file() {
    let app = app("win32");
    app.write(&app.project, r#"{ "theme": "forest" }"#);
    // The app's and the project's settings are known from here on, so the questions below need no disk.
    assert_eq!(app.theme(), "forest");
    app.write(&app.project, r#"{ "theme": "ember" }"#);
    let file = config_file(&app.project);
    let reads = || {
        let reads = app.disk.reads.lock().unwrap();
        reads.iter().filter(|read| **read == file).count()
    };
    let before = reads();
    let slow = app.disk.slow.hold();
    let (settings, project) = (app.settings.clone(), app.project.clone());
    let reader = std::thread::spawn(move || settings.load_project_overrides(&project));
    app.until(|| reads() == before + 1).await;

    // Asked on a thread of their own, so that a question which waits fails the test instead of stopping it.
    let (sender, answer) = std::sync::mpsc::channel();
    let (settings, project) = (app.settings.clone(), app.project.clone());
    std::thread::spawn(move || {
        let theme = settings.load()["theme"].clone();
        sender
            .send((theme, settings.known_project_overrides(&project)))
            .ok();
    });
    assert_eq!(
        answer.recv_timeout(Duration::from_secs(30)),
        Ok((json!("dark"), Some(themed("forest")))),
        "an answer while the disk is held"
    );
    assert!(!reader.is_finished(), "the file is still being read");
    drop(slow);
    assert_eq!(reader.join().unwrap(), Some(themed("ember")));
}

#[tokio::test]
async fn a_save_says_whether_it_is_on_the_disk() {
    let app = app("win32");
    assert!(app.settings.save_later(&themed("forest")).await);
    assert_eq!(app.own_theme_on_disk(), "forest");
    app.writer.refuses.store(true, Ordering::Relaxed);
    assert!(!app.settings.save_later(&themed("clay")).await);
    assert_eq!(
        (
            app.own_theme_on_disk().as_str(),
            app.settings.load()["theme"].as_str()
        ),
        ("forest", Some("clay"))
    );
    app.settings
        .save_project_overrides_later(&app.project, themed("sky"));
    assert!(!app.settings.project_overrides_written(&app.project).await);
    app.writer.refuses.store(false, Ordering::Relaxed);
    assert!(app.settings.save(&themed("ember")));
    assert_eq!(app.own_theme_on_disk(), "ember");
}

#[tokio::test]
async fn a_quit_right_after_a_save_loses_nothing() {
    let app = app("win32");
    app.write(&app.project, r#"{ "note": "by hand" }"#);
    // This thread runs the work too, and never gets to it before the quit.
    drop(app.settings.save_later(&themed("forest")));
    app.settings
        .save_project_overrides_later(&app.project, themed("sky"));
    app.settings.flush_unwritten_project_overrides();
    assert_eq!(
        (app.own_theme_on_disk(), app.theme_on_disk()),
        ("forest".to_owned(), "sky".to_owned())
    );
    assert!(app.settings.project_overrides_written(&app.project).await);
    assert_eq!(app.theme(), "sky");
}

/// The original writes at once, and makes the folder for it.
#[tokio::test]
async fn the_first_settings_of_a_project_survive_a_quit() {
    let app = app("win32");
    app.settings
        .save_project_overrides_later(&app.project, themed("sky"));
    app.settings.flush_unwritten_project_overrides();
    assert_eq!(app.theme_on_disk(), "sky");
}

#[tokio::test]
async fn a_read_on_another_thread_never_undoes_a_save() {
    let app = app("win32");
    app.write(&app.project, r#"{ "theme": "forest" }"#);
    let slow = app.disk.slow.hold();
    let read = tokio::spawn(app.settings.load_project_overrides_later(&app.project));
    let file = config_file(&app.project);
    app.until(|| app.disk.reads.lock().unwrap().contains(&file))
        .await;
    app.settings
        .save_project_overrides_later(&app.project, themed("sky"));
    drop(slow);
    assert_eq!(read.await.unwrap(), Some(themed("sky")));
    assert!(app.settings.project_overrides_written(&app.project).await);
    app.write(&app.project, r#"{ "theme": "rust" }"#);
    let read = app.settings.load_project_overrides_later(&app.project);
    assert_eq!(read.await, Some(themed("rust")));
    assert_eq!(app.theme(), "rust");
}
