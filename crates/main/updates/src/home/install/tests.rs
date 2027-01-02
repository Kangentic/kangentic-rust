use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use kangentic_analytics::analytics::handled_report::ReportDetails;
use kangentic_config::config::WriteFailureNotices;
use kangentic_config::disk::LocalDisk;
use kangentic_config::outside::{self, HandledReport, ReportTags};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_startup::files::{JsonFiles, LocalJsonDisk};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;
use crate::KIND_FILE;
use crate::home::base::{MANIFEST, manifest};
use crate::install::fake::FakePrograms;

/// Keeps the stage of each warning.
#[derive(Default)]
struct Reports(Mutex<Vec<String>>);

impl ErrorReports for Reports {
    fn report_handled_error(&self, _: &Caught, details: ReportDetails) -> bool {
        assert_eq!(details.level, ReportLevel::Warning);
        assert_eq!(details.tags["source"], "updater_home_install");
        held(&self.0).push(details.tags["stage"].clone());
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct Nobody;

impl outside::ErrorReports for Nobody {
    fn report(&self, _: &'static str, _: &CaughtError, _: ReportTags, _: outside::ReportLevel) {}

    fn send(&self, _: HandledReport) {}
}

/// A computer with the package of version 1.0.0.
struct Computer {
    folder: TempDir,
    program: PathBuf,
    root: PathBuf,
    programs: Arc<FakePrograms>,
    reports: Arc<Reports>,
}

impl Computer {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().canonicalize().unwrap();
        let computer = Self {
            program: home.join("lib").join("App").join("app"),
            root: home.join("versions"),
            folder,
            programs: Arc::default(),
            reports: Arc::default(),
        };
        let lib = computer.program.parent().unwrap();
        let [inside, name] = MANIFEST;
        fs::create_dir_all(lib.join(inside)).unwrap();
        fs::write(lib.join(KIND_FILE), "deb").unwrap();
        fs::write(lib.join(inside).join(name), manifest("1.0.0", "2.35")).unwrap();
        fs::write(&computer.program, "app").unwrap();
        computer
    }

    /// Unpacks these versions and lists them, as the package of this computer did.
    fn has(&self, versions: &Value) {
        for version in versions.as_object().unwrap().keys() {
            fs::create_dir_all(self.root.join(version)).unwrap();
            fs::write(self.root.join(version).join("app"), version).unwrap();
        }
        let state = json!({ "versions": versions }).to_string();
        fs::write(self.root.join("state.json"), state).unwrap();
        let mut record = Record::load(&self.root).unwrap();
        record.base = base_of(&self.program);
        record.save(&self.root).unwrap();
    }

    /// The app, started from one of the versions or from the package.
    fn app(&self, version: Option<&str>) -> Arc<HomeInstall> {
        let program = version.map_or(self.program.clone(), |version| {
            self.root.join(version).join("app")
        });
        let (programs, reports) = (self.programs.clone(), self.reports.clone());
        HomeInstall::find(self.root.clone(), &program, programs, reports).unwrap()
    }

    fn folders(&self) -> BTreeSet<String> {
        let entries = fs::read_dir(&self.root).unwrap();
        let folders = entries.filter(|entry| entry.as_ref().unwrap().path().is_dir());
        folders
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    fn listed(&self) -> Vec<String> {
        let record = Record::load(&self.root).unwrap();
        record.listed().map(str::to_owned).collect()
    }

    fn warned(&self) -> Vec<String> {
        std::mem::take(&mut *held(&self.reports.0))
    }
}

impl Computer {
    /// What the updater asks, in the app that was started from there.
    fn updater(&self, version: Option<&str>) -> HomeOfUpdater {
        HomeOfUpdater {
            home: self.app(version),
            runtime: Handle::current(),
        }
    }

    /// The program that unpacks a deb leaves this version in every one.
    fn unpacks(&mut self, version: &str) {
        let manifest = manifest(version, "2.35");
        let app = self
            .program
            .strip_prefix(self.program.ancestors().last().unwrap());
        // The folder in a package is the one it is installed in.
        let folder = app.unwrap().parent().unwrap().to_owned();
        self.programs = Arc::new(FakePrograms {
            has: ["dpkg-deb"].into(),
            leaves: Some(Box::new(move |name, arguments| {
                if name == "dpkg-deb" {
                    let app = Path::new(&arguments[2]).join(&folder);
                    let [inside, name] = MANIFEST;
                    fs::create_dir_all(app.join(inside)).unwrap();
                    fs::write(app.join(inside).join(name), &manifest).unwrap();
                    fs::write(app.join("app"), "app").unwrap();
                }
            })),
            ..FakePrograms::default()
        });
    }

    fn deb(&self) -> String {
        let deb = self.folder.path().join("app.deb");
        fs::write(&deb, "deb").unwrap();
        deb.to_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn an_unpacked_version_is_listed_and_the_next_start_may_open_it() {
    let mut computer = Computer::new();
    computer.unpacks("1.1.0");
    let (deb, updater) = (computer.deb(), computer.updater(None));
    assert!(updater.can_install("1.1.0") && !updater.is_installed("1.1.0"));
    let unpacked = updater.install("1.1.0", &deb).await.unwrap();
    assert_eq!(unpacked, Unpacked::Ready);
    assert!(updater.is_installed("1.1.0"));
    assert_eq!(computer.listed(), ["1.1.0"]);
    // The release it replaces may never have run.
    assert!(held(&updater.home.prunes).is_some());
    updater.select("1.1.0");
    let record = Record::load(&computer.root).unwrap();
    assert_eq!(record.selected.as_deref(), Some("1.1.0"));
    assert_eq!(record.base, base_of(&computer.program));
    assert!(!updater.can_install("../1.1.0"), "no name of a version");
    // A folder without its line in the record is never started.
    fs::create_dir(computer.root.join("1.2.0")).unwrap();
    assert!(!updater.is_installed("1.2.0"));
    fs::remove_dir_all(computer.root.join("1.1.0")).unwrap();
    assert!(!updater.is_installed("1.1.0"));
}

/// Nothing says what it left behind, so the updater tries it once more.
#[tokio::test]
async fn an_unpack_that_stops_in_the_middle_was_cut_off_and_the_next_one_works() {
    let mut computer = Computer::new();
    computer.unpacks("1.1.0");
    let programs = Arc::get_mut(&mut computer.programs).unwrap();
    let (leaves, is_first) = (programs.leaves.take().unwrap(), AtomicBool::new(true));
    programs.leaves = Some(Box::new(move |name, arguments| {
        assert!(!is_first.swap(false, Ordering::Relaxed), "it stops");
        leaves(name, arguments);
    }));
    let (deb, updater) = (computer.deb(), computer.updater(None));
    let error = updater.install("1.1.0", &deb).await.unwrap_err();
    assert_eq!(error.facts().killed, Some(true));
    assert!(!updater.is_installed("1.1.0"));
    let unpacked = updater.install("1.1.0", &deb).await.unwrap();
    assert_eq!(unpacked, Unpacked::Ready);
    assert_eq!(computer.folders(), names(&["1.1.0"]));
}

/// Somebody quits and opens the app again at once. The old one would take away the folder that the new one unpacks into.
#[test]
fn the_end_of_the_app_waits_for_no_unpack() {
    let mut computer = Computer::new();
    computer.unpacks("1.1.0");
    let (begins, has_begun) = mpsc::channel();
    let (goes_on, waits) = mpsc::channel::<()>();
    let (waits, is_over) = (Mutex::new(waits), Arc::new(AtomicBool::new(false)));
    let ends = Arc::clone(&is_over);
    let programs = Arc::get_mut(&mut computer.programs).unwrap();
    programs.leaves = Some(Box::new(move |_, _| {
        begins.send(()).unwrap();
        // So that the test ends when the app does wait.
        let _ = held(&waits).recv_timeout(Duration::from_secs(10));
        ends.store(true, Ordering::Relaxed);
    }));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let updater = computer.updater(None);
        drop(updater.install("1.1.0", &computer.deb()));
    });
    has_begun.recv().unwrap();
    drop(runtime);
    assert!(!is_over.load(Ordering::Relaxed));
    goes_on.send(()).unwrap();
}

#[tokio::test]
async fn a_version_that_cannot_run_from_the_home_folder_is_not_listed() {
    let mut computer = Computer::new();
    computer.unpacks("1.1.0");
    Arc::get_mut(&mut computer.programs).unwrap().glibc = Some("2.31");
    let (deb, updater) = (computer.deb(), computer.updater(None));
    let unpacked = updater.install("1.1.0", &deb).await.unwrap();
    assert_eq!(unpacked, Unpacked::UnsupportedSystem);
    assert!(computer.listed().is_empty() && computer.folders().is_empty());
    assert!(held(&updater.home.prunes).is_none());
}

#[tokio::test]
async fn an_unpacked_version_that_cannot_be_listed_is_not_installed() {
    let mut computer = Computer::new();
    computer.unpacks("1.1.0");
    let (deb, updater) = (computer.deb(), computer.updater(None));
    let part = format!("state.json.tmp.{}", std::process::id());
    fs::create_dir_all(computer.root.join(part)).unwrap();
    updater.install("1.1.0", &deb).await.unwrap_err();
    assert!(!updater.is_installed("1.1.0"));
}

#[tokio::test]
async fn a_version_for_the_package_manager_is_remembered_until_that_installs_one() {
    let computer = Computer::new();
    computer
        .has(&json!({ "1.1.0": { "confirmed": true }, "1.2.0": {}, "1.3.0": { "failed": true } }));
    let updater = computer.updater(Some("1.1.0"));
    assert!(
        updater.has_version_for_package_manager(),
        "1.3.0 failed here"
    );
    assert!(!updater.can_install("1.3.0"));
    assert!(updater.is_installed("1.2.0"));
    updater.leave_to_package_manager("1.2.0");
    assert!(!updater.is_installed("1.2.0") && !updater.can_install("1.2.0"));
    assert!(
        !computer.updater(None).can_install("1.2.0"),
        "the next run knows"
    );
    // The newest one runs, and what it left behind counts no more.
    computer.has(&json!({ "1.1.0": { "failed": true }, "1.3.0": { "confirmed": true } }));
    assert!(
        !computer
            .updater(Some("1.3.0"))
            .has_version_for_package_manager()
    );

    // Also on a disk that keeps nothing.
    let updater = computer.updater(Some("1.3.0"));
    let part = format!("state.json.tmp.{}", std::process::id());
    fs::create_dir(computer.root.join(part)).unwrap();
    updater.leave_to_package_manager("1.4.0");
    assert_eq!(computer.warned(), ["needs_package"]);
    assert!(!updater.can_install("1.4.0") && updater.has_version_for_package_manager());
}

#[tokio::test]
async fn the_switch_for_updates_is_written_only_when_it_changes() {
    let computer = Computer::new();
    let updater = computer.updater(None);
    updater.note_auto_update(true);
    assert!(!computer.root.exists());
    for is_enabled in [false, true] {
        updater.note_auto_update(is_enabled);
        let record = Record::load(&computer.root).unwrap();
        assert_eq!(record.auto_update, Some(is_enabled));
    }
    assert_eq!(
        Some(&*updater.package_folder()),
        computer.program.parent().unwrap().to_str()
    );
    assert!(!updater.is_rpm());
}

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

#[tokio::test(start_paused = true)]
async fn a_version_that_works_says_so_at_once_and_old_ones_go_a_minute_later() {
    let computer = Computer::new();
    computer.has(&json!({
        "1.1.0": { "confirmed": true }, "1.2.0": { "confirmed": true },
        "1.3.0": { "unconfirmedStarts": 1 },
    }));
    let app = computer.app(Some("1.3.0"));
    app.confirm(&Handle::current());
    let state = Record::load(&computer.root).unwrap().state("1.3.0");
    let state = state.unwrap();
    assert_eq!((state.unconfirmed_starts, state.confirmed), (Some(0), true));
    tokio::time::sleep(PRUNES_AFTER - Duration::from_millis(1)).await;
    // Counted from the last window that opened.
    app.confirm(&Handle::current());
    tokio::time::sleep(PRUNES_AFTER - Duration::from_millis(1)).await;
    assert_eq!(computer.folders(), names(&["1.1.0", "1.2.0", "1.3.0"]));
    tokio::time::sleep(Duration::from_millis(2)).await;
    while computer.folders().len() == 3 {
        tokio::task::yield_now().await;
    }
    assert_eq!(computer.folders(), names(&["1.2.0", "1.3.0"]));
    assert_eq!(computer.listed(), ["1.2.0", "1.3.0"]);
    assert!(computer.warned().is_empty());
}

#[tokio::test]
async fn somebody_without_an_update_gets_no_folder() {
    let computer = Computer::new();
    computer.app(None).confirm(&Handle::current());
    assert!(!computer.root.exists());
    assert!(held(&computer.app(None).prunes).is_none());
}

#[test]
fn a_version_that_somebody_still_runs_stays() {
    let computer = Computer::new();
    computer.has(&json!({
        "1.1.0": { "confirmed": true }, "1.2.0": { "confirmed": true }, "1.3.0": { "confirmed": true },
    }));
    // Its core works on with the agents.
    *computer.programs.running.lock().unwrap() = vec![computer.root.join("1.1.0").join("app")];
    let app = computer.app(Some("1.3.0"));
    assert!(app.prune().unwrap().is_empty());
    assert_eq!(computer.listed(), ["1.1.0", "1.2.0", "1.3.0"]);
    computer.programs.running.lock().unwrap().clear();
    assert_eq!(app.prune().unwrap(), ["1.1.0"]);
    assert_eq!(computer.folders(), names(&["1.2.0", "1.3.0"]));
}

/// Its update would be tried again at every check.
#[test]
fn a_newer_version_that_cannot_run_here_is_remembered_without_its_folder() {
    let computer = Computer::new();
    computer.has(&json!({
        "1.1.0": { "failed": true }, "1.2.0": { "confirmed": true }, "1.3.0": { "needsPackage": true },
    }));
    assert_eq!(
        computer.app(Some("1.2.0")).prune().unwrap(),
        ["1.1.0", "1.3.0"]
    );
    assert_eq!(computer.folders(), names(&["1.2.0"]));
    assert_eq!(computer.listed(), ["1.2.0", "1.3.0"]);
}

/// The Electron app before this one left them, with its own package as their base. Each is a whole app.
#[test]
fn the_versions_of_another_package_go_with_all_that_lies_beside_them() {
    let computer = Computer::new();
    computer.has(&json!({ "0.77.0": { "confirmed": true }, "2.0.0": { "confirmed": true } }));
    let mut record = Record::load(&computer.root).unwrap();
    record.base.as_mut().unwrap().program = "/opt/App/app".to_owned();
    record.auto_update = Some(false);
    record.save(&computer.root).unwrap();
    for folder in [".staging-0.78.0", ".launch-profile", "notes"] {
        fs::create_dir_all(computer.root.join(folder).join("inside")).unwrap();
    }
    fs::write(computer.root.join(".staging-file"), "").unwrap();
    assert_eq!(computer.app(None).prune().unwrap(), ["0.77.0", "2.0.0"]);
    // Nobody knows that folder, and nobody asked for its end.
    assert_eq!(computer.folders(), names(&["notes"]));
    let record = Record::load(&computer.root).unwrap();
    assert_eq!(record.listed().count(), 0);
    assert_eq!(record.auto_update, Some(false));
    assert!(record.is_of(&base_of(&computer.program).unwrap()));
}

#[cfg(unix)]
#[test]
fn what_a_link_leads_to_stays() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": { "failed": true } }));
    let mine = computer.folder.path().join("mine");
    fs::create_dir_all(mine.join("inside")).unwrap();
    for link in ["1.2.0", ".launch-profile", ".staging-1.3.0", "1.1.0/link"] {
        std::os::unix::fs::symlink(&mine, computer.root.join(link)).unwrap();
    }
    assert_eq!(computer.app(None).prune().unwrap(), ["1.1.0"]);
    assert!(mine.join("inside").exists());
    assert!(computer.root.join("1.2.0").exists());
}

#[test]
fn nothing_is_deleted_by_a_record_that_cannot_be_read_or_written() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": { "failed": true } }));
    let part = format!("state.json.tmp.{}", std::process::id());
    fs::create_dir(computer.root.join(&part)).unwrap();
    assert!(computer.app(None).prune().unwrap().is_empty());
    assert_eq!(computer.warned(), ["prune"]);
    fs::remove_dir(computer.root.join(part)).unwrap();
    fs::write(computer.root.join("state.json"), "{\"versions\":").unwrap();
    assert!(computer.app(None).prune().is_err());
    assert!(computer.root.join("1.1.0").exists());
}

/// The app goes on, and the next start tries again.
#[tokio::test(start_paused = true)]
async fn a_record_that_cannot_be_read_is_told_and_stays_as_it_is() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": { "failed": true } }));
    let state = computer.root.join("state.json");
    fs::write(&state, "{\"versions\":").unwrap();
    let updater = computer.updater(None);
    updater.select("1.1.0");
    assert_eq!(computer.warned(), ["select"]);
    assert_eq!(fs::read_to_string(&state).unwrap(), "{\"versions\":");

    updater.home.confirm(&Handle::current());
    tokio::time::sleep(PRUNES_AFTER + Duration::from_millis(1)).await;
    while held(&computer.reports.0).is_empty() {
        tokio::task::yield_now().await;
    }
    assert_eq!(computer.warned(), ["prune"]);
    assert!(computer.root.join("1.1.0").exists());

    fs::remove_file(&state).unwrap();
    fs::create_dir(&state).unwrap();
    // One run tells the same failure once, so this is the next one.
    computer.updater(None).select("1.1.0");
    assert_eq!(computer.warned(), ["select"]);
    assert!(state.is_dir());
}

#[test]
fn a_program_without_a_package_has_no_home_folder() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": {} }));
    let find = |program: &Path| {
        let (programs, reports) = (computer.programs.clone(), computer.reports.clone());
        HomeInstall::find(computer.root.clone(), program, programs, reports)
    };
    assert!(find(&computer.folder.path().join("elsewhere")).is_none());
    let version = computer.root.join("1.1.0").join("app");
    assert!(find(&version).is_some());
    // Somebody has removed the package.
    fs::remove_file(&computer.program).unwrap();
    assert!(find(&version).is_none());
}

#[test]
fn the_first_start_of_a_version_is_its_install() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": {}, "1.2.0": {}, "1.3.0": { "confirmed": true } }));
    let data = computer.folder.path().join("data");
    fs::create_dir(&data).unwrap();
    let notices = Arc::new(WriteFailureNotices::new(Arc::new(Nobody)));
    let writer = Arc::new(JsonFiles::new(Arc::new(LocalJsonDisk), notices));
    let installs = InstallRecordFile::new(&data, Arc::new(LocalDisk), writer);
    let starts = |version: Option<&str>| {
        computer.app(version).note_first_launch(&installs, 7);
        installs.read().trigger
    };
    assert_eq!(starts(None), None);
    assert_eq!(starts(Some("1.3.0")), None, "it has run before");
    let trigger = |word, version: &str, started_at: i64| UpdateTrigger {
        word,
        version: version.to_owned(),
        started_at: started_at.into(),
        installer_pid: None,
    };
    let launch = trigger(UpdateTriggerWord::Launch, "1.1.0", 7);
    assert_eq!(starts(Some("1.1.0")), Some(launch));
    let restart = trigger(UpdateTriggerWord::Restart, "1.2.0", 5);
    installs.patch(&UpdateInstallRecord {
        trigger: Some(restart.clone()),
        ..UpdateInstallRecord::default()
    });
    assert_eq!(starts(Some("1.2.0")), Some(restart));
}
