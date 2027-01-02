//! The cases of `updater-launch-install.test.ts` of the desktop app. A wrong end is a click that opens nothing, and a try that is
//! not saved first would run an installer that fails at each start.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Mutex;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kangentic_agent_common::Platform;
use kangentic_config::disk::LocalDisk;
use kangentic_config::outside::SafeWrite;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha512};
use url::Url;

use super::*;
use crate::choice::Wanted;
use crate::feed::PLACE_FILE;
use crate::install::fake::{FakePrograms, INSTALLER};
use crate::net::{Answer, Body, Lost, REFUSED};

const PACKAGE: &[u8] = b"the installer";
const NAME: &str = "app-1.1.0.exe";

fn hash(bytes: &[u8]) -> String {
    STANDARD.encode(Sha512::digest(bytes))
}

struct Text(Option<Vec<u8>>);

#[async_trait]
impl Body for Text {
    async fn piece(&mut self) -> Result<Option<Vec<u8>>, Lost> {
        Ok(self.0.take())
    }
}

enum Server {
    Answers(Vec<u8>),
    IsGone,
    NeverAnswers,
}

#[async_trait]
impl Net for Server {
    async fn get(&self, _: &Url, _: Option<&str>) -> Result<Answer, Lost> {
        let body = match self {
            Self::Answers(body) => body.clone(),
            Self::IsGone => return Err(REFUSED),
            Self::NeverAnswers => std::future::pending().await,
        };
        Ok(Answer {
            status: 200,
            body: Box::new(Text(Some(body))),
        })
    }
}

fn offers(version: &str, hash: &str) -> Server {
    let text = format!("version: {version}\nfiles:\n  - url: app.exe\n    sha512: '{hash}'\n");
    Server::Answers(text.into_bytes())
}

/// Writes as the app does, until the disk is full.
#[derive(Default)]
struct Writer {
    is_full: AtomicBool,
    written: Mutex<Vec<Value>>,
}

impl SafeWrite for Writer {
    fn write_json(&self, path: &Path, value: &Value, _: &'static str) -> bool {
        if self.is_full.load(Ordering::Relaxed) {
            return false;
        }
        self.written.lock().unwrap().push(value.clone());
        std::fs::write(path, value.to_string()).is_ok()
    }
}

struct World {
    folder: tempfile::TempDir,
    server: Server,
    programs: FakePrograms,
    writer: Arc<Writer>,
    is_automatic: bool,
    is_used: bool,
    was_asked: Cell<bool>,
}

impl World {
    /// Version 1.1.0 is on the disk, as our own download leaves it, and the feed offers it.
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let place =
            "provider: generic\nurl: http://127.0.0.1:1\nupdaterCacheDirName: app-updater\n";
        std::fs::write(folder.path().join(PLACE_FILE), place).unwrap();
        let world = Self {
            server: offers("1.1.0", &hash(PACKAGE)),
            programs: FakePrograms {
                signers: [
                    folder.path().join("app.exe"),
                    pending(folder.path()).join(NAME),
                ]
                .map(|file| (file, "We".to_owned()))
                .into(),
                ..FakePrograms::default()
            },
            folder,
            writer: Arc::default(),
            is_automatic: true,
            is_used: false,
            was_asked: Cell::default(),
        };
        let wanted = Wanted {
            url: Url::parse("http://127.0.0.1:1/app.exe").unwrap(),
            name: NAME.to_owned(),
            sha512: hash(PACKAGE),
        };
        let cache = Cache::new(world.folder.path(), "app-updater");
        let server = Server::Answers(PACKAGE.to_vec());
        cache.get(&server, &wanted).await.unwrap();
        world.knows(&json!({ "downloadedVersion": "1.1.0" }));
        world
    }

    fn pending(&self) -> PathBuf {
        pending(self.folder.path())
    }

    fn note(&self) -> PathBuf {
        self.pending().join("reopen-after-update")
    }

    fn describes(&self, name: &str, needs_administrator: impl Into<Value>) {
        let needs_administrator: Value = needs_administrator.into();
        let about = json!({
            "fileName": name, "sha512": hash(PACKAGE), "isAdminRightsRequired": needs_administrator,
        });
        std::fs::write(self.pending().join("update-info.json"), about.to_string()).unwrap();
    }

    fn record_file(&self) -> PathBuf {
        self.folder.path().join("update-install.json")
    }

    fn knows(&self, record: &Value) {
        std::fs::write(self.record_file(), record.to_string()).unwrap();
    }

    /// An install that began so long ago.
    fn began(&self, word: &str, version: &str, age: Duration) {
        let mut trigger = json!({
            "word": word, "version": version,
            "startedAt": millis() - u64::try_from(age.as_millis()).unwrap(),
        });
        if word == "launch" {
            trigger["installerPid"] = INSTALLER.into();
        }
        self.knows(&json!({ "downloadedVersion": "1.1.0", "trigger": trigger }));
    }

    fn record(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.record_file()).unwrap()).unwrap()
    }

    async fn launches(&mut self) -> Launch {
        let writer = Arc::clone(&self.writer) as Arc<dyn SafeWrite>;
        let record = InstallRecordFile::new(self.folder.path(), Arc::new(LocalDisk), writer);
        let programs = Arc::new(std::mem::take(&mut self.programs));
        let server = std::mem::replace(&mut self.server, Server::IsGone);
        let launching = Launching {
            here: Here {
                version: "1.0.0".to_owned(),
                system: Platform::Windows,
                processor: "x86_64",
                kernel: "10.0.26100".to_owned(),
                program: self.folder.path().join("app.exe"),
                resources: self.folder.path().to_owned(),
                caches: Some(self.folder.path().to_owned()),
                title: "The App".to_owned(),
                package: None,
            },
            net: Arc::new(server),
            programs: Arc::clone(&programs) as Arc<dyn Programs>,
            record: &record,
        };
        let is_used = async {
            self.was_asked.set(true);
            self.is_used
        };
        let launch = launching.run(record.read(), self.is_automatic, is_used);
        let launch = launch.await;
        drop(launching);
        self.programs = Arc::into_inner(programs).unwrap();
        launch
    }

    /// The installers that were started.
    fn started(&self) -> Vec<String> {
        self.programs.asked()
    }
}

fn pending(caches: &Path) -> PathBuf {
    caches.join("app-updater").join("pending")
}

const SECONDS: Duration = Duration::from_secs(3);
const TOO_LONG: Duration = Duration::from_millis(2 * 60 * 1000 + 1);

/// Without /S, which would hide the window. --force-run opens the new version.
#[tokio::test]
async fn a_downloaded_version_is_installed_in_sight_and_the_try_is_saved_first() {
    let mut world = World::new().await;
    assert_eq!(world.launches().await, Launch::Ends);
    let file = world.pending().join(NAME);
    let start = format!("start {}|--updated|--force-run", file.display());
    assert_eq!(world.started(), [start]);
    let written = world.writer.written.lock().unwrap().clone();
    assert_eq!(written.len(), 2);
    assert_eq!(written[0]["triedAtLaunch"], "1.1.0");
    assert_eq!(written[0]["trigger"]["word"], "launch");
    assert_eq!(written[0]["trigger"]["version"], "1.1.0");
    assert_eq!(written[0]["trigger"].get("installerPid"), None);
    assert_eq!(written[1]["trigger"]["installerPid"], INSTALLER);
    assert_eq!(written[1]["triedAtLaunch"], "1.1.0");
    assert_eq!(world.record(), written[1]);
}

/// The desktop app writes the same folder, with one name more in it.
#[tokio::test]
async fn a_package_that_the_desktop_app_downloaded_is_installed_too() {
    // Only `true` is a yes there.
    for needs_administrator in [json!(false), Value::Null, json!("true"), json!(1)] {
        let mut world = World::new().await;
        world.describes(NAME, needs_administrator.clone());
        assert_eq!(
            world.launches().await,
            Launch::Ends,
            "{needs_administrator}"
        );
    }
}

#[tokio::test]
async fn another_version_that_was_tried_holds_this_one_up_no_longer() {
    let mut world = World::new().await;
    world.knows(&json!({ "downloadedVersion": "1.1.0", "triedAtLaunch": "1.0.5" }));
    assert_eq!(world.launches().await, Launch::Ends);
    assert_eq!(world.record()["triedAtLaunch"], "1.1.0");
}

#[tokio::test]
async fn the_app_opens_and_asks_nobody_when_nothing_is_to_be_installed() {
    type Arranges = fn(&mut World);
    let cases: [(&str, Arranges); 10] = [
        ("nothing was downloaded", |world| world.knows(&json!({}))),
        ("the running version was downloaded", |world| {
            world.knows(&json!({ "downloadedVersion": "1.0.0" }));
        }),
        ("this version was tried before", |world| {
            world.knows(&json!({ "downloadedVersion": "1.1.0", "triedAtLaunch": "1.1.0" }));
        }),
        ("the build has no feed", |world| {
            std::fs::remove_file(world.folder.path().join(PLACE_FILE)).unwrap();
        }),
        ("the package is gone", |world| {
            std::fs::remove_file(world.pending().join(NAME)).unwrap();
        }),
        ("nobody described the package", |world| {
            std::fs::remove_file(world.pending().join("update-info.json")).unwrap();
        }),
        ("it needs an administrator", |world| {
            world.describes(NAME, true)
        }),
        ("its name leads out of the folder", |world| {
            // A whole installer is there, so only the look at the name can refuse it.
            std::fs::write(world.pending().join("..").join(NAME), PACKAGE).unwrap();
            world.describes(&format!("../{NAME}"), false);
        }),
        ("it is no installer", |world| {
            std::fs::write(world.pending().join("app.zip"), PACKAGE).unwrap();
            world.describes("app.zip", false);
        }),
        ("automatic updates are off", |world| {
            world.is_automatic = false
        }),
    ];
    for (case, arranges) in cases {
        let mut world = World::new().await;
        arranges(&mut world);
        // It would wait for the limit if it asked.
        world.server = Server::NeverAnswers;
        assert_eq!(world.launches().await, Launch::Opens, "{case}");
        assert!(!world.was_asked.get(), "{case}");
        assert!(world.started().is_empty(), "{case}");
    }
}

#[test]
fn a_usual_start_reads_the_record_and_nothing_else() {
    let record = |downloaded: Option<&str>| UpdateInstallRecord {
        downloaded_version: downloaded.map(str::to_owned),
        ..UpdateInstallRecord::default()
    };
    assert!(!names_a_newer_version(&record(None), "1.0.0"));
    assert!(!names_a_newer_version(&record(Some("1.0.0")), "1.0.0"));
    assert!(names_a_newer_version(&record(Some("1.0.1")), "1.0.0"));
    let began = UpdateInstallRecord {
        trigger: Some(UpdateTrigger {
            word: UpdateTriggerWord::Quit,
            version: "1.1.0".to_owned(),
            started_at: 1.into(),
            installer_pid: None,
        }),
        ..record(Some("1.0.0"))
    };
    assert!(names_a_newer_version(&began, "1.0.0"));
    assert!(!names_a_newer_version(&began, "1.1.0"));
}

/// The window was closed and the core went on with the agents. The installer would end them.
#[tokio::test]
async fn nothing_is_installed_while_the_app_still_runs() {
    let mut world = World::new().await;
    world.is_used = true;
    assert_eq!(world.launches().await, Launch::Opens);
    assert!(world.was_asked.get() && world.started().is_empty());
    assert_eq!(world.record().get("triedAtLaunch"), None);
}

#[tokio::test]
async fn the_app_opens_and_keeps_its_try_when_the_package_is_not_the_one_to_install() {
    type Arranges = fn(&mut World);
    let cases: [(&str, Arranges); 8] = [
        ("this Windows is too old for it", |world| {
            let Server::Answers(feed) = &mut world.server else {
                unreachable!("the feed answers at first");
            };
            feed.extend(b"minimumSystemVersion: 11.0.0\n");
        }),
        ("the feed has a newer version", |world| {
            world.server = offers("1.2.0", "another");
        }),
        ("the feed has another file", |world| {
            world.server = offers("1.1.0", "another");
        }),
        ("the file is damaged", |world| {
            std::fs::write(world.pending().join(NAME), "cut sho").unwrap();
        }),
        ("the feed has no update", |world| {
            world.server = offers("1.0.0", &hash(PACKAGE));
        }),
        ("there is no network", |world| world.server = Server::IsGone),
        ("the feed is broken", |world| {
            world.server = Server::Answers(b"<html>".to_vec());
        }),
        ("somebody else signed it", |world| {
            let file = world.pending().join(NAME);
            world.programs.signers.insert(file, "Somebody".to_owned());
        }),
    ];
    for (case, arranges) in cases {
        let mut world = World::new().await;
        arranges(&mut world);
        // The third question of a feed that nobody answers comes after some seconds.
        tokio::time::pause();
        assert_eq!(world.launches().await, Launch::Opens, "{case}");
        tokio::time::resume();
        assert!(world.started().is_empty(), "{case}");
        assert_eq!(world.record().get("triedAtLaunch"), None, "{case}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_app_opens_at_the_limit_when_the_feed_never_answers() {
    let mut world = World::new().await;
    world.server = Server::NeverAnswers;
    let began = tokio::time::Instant::now();
    assert_eq!(world.launches().await, Launch::Opens);
    assert_eq!(began.elapsed(), Duration::from_secs(4));
    assert!(world.started().is_empty());
}

#[test]
fn a_package_is_read_no_further_once_nobody_waits_for_it() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(NAME);
    std::fs::write(&file, PACKAGE).unwrap();
    let waiting = Waiting {
        file,
        sha512: hash(PACKAGE),
    };
    let stop = Arc::new(AtomicBool::new(false));
    assert!(waiting.checked(&stop).is_some());
    drop(StopsReading(Arc::clone(&stop)));
    assert!(waiting.checked(&stop).is_none());
}

#[tokio::test]
async fn an_installer_that_does_not_start_is_never_tried_again() {
    let mut world = World::new().await;
    world.programs.starts_nothing = true;
    assert_eq!(world.launches().await, Launch::Opens);
    assert_eq!(world.started().len(), 1);
    assert_eq!(world.record()["triedAtLaunch"], "1.1.0");
    world.programs.starts_nothing = false;
    world.server = offers("1.1.0", &hash(PACKAGE));
    assert_eq!(world.launches().await, Launch::Opens);
    assert!(world.started().is_empty());
}

#[tokio::test]
async fn nothing_is_installed_when_the_try_cannot_be_saved() {
    let mut world = World::new().await;
    world.writer.is_full.store(true, Ordering::Relaxed);
    assert_eq!(world.launches().await, Launch::Opens);
    assert!(world.started().is_empty());
}

#[tokio::test]
async fn a_second_click_during_an_install_at_a_start_ends_quietly() {
    let mut world = World::new().await;
    world.began("launch", "1.1.0", SECONDS);
    world.programs.is_running = true;
    assert_eq!(world.launches().await, Launch::Ends);
    assert!(world.started().is_empty());
}

#[tokio::test]
async fn the_app_opens_after_an_install_at_a_start_that_is_over() {
    for (case, version, age, is_running) in [
        ("the installer failed", "1.1.0", SECONDS, false),
        ("the installer hangs", "1.1.0", TOO_LONG, true),
        // The installer opened it, and is there for a moment longer.
        ("this is the new version", "1.0.0", SECONDS, true),
    ] {
        let mut world = World::new().await;
        world.began("launch", version, age);
        let mut record = world.record();
        record["triedAtLaunch"] = "1.1.0".into();
        world.knows(&record);
        world.programs.is_running = is_running;
        assert_eq!(world.launches().await, Launch::Opens, "{case}");
        assert!(world.started().is_empty(), "{case}");
    }
}

/// The note names a start that was cut off before it said which process it began, or one whose try nobody saved.
#[tokio::test]
async fn an_install_at_a_start_that_nobody_can_see_is_begun_again() {
    for names_process in [false, true] {
        let mut world = World::new().await;
        world.began("launch", "1.1.0", SECONDS);
        let mut record = world.record();
        if !names_process {
            let trigger = record["trigger"].as_object_mut().unwrap();
            trigger.remove("installerPid");
        }
        world.knows(&record);
        world.programs.is_running = !names_process;
        assert_eq!(world.launches().await, Launch::Ends);
        assert_eq!(world.started().len(), 1);
    }
}

/// The installer of a quit would end this start, and open nothing afterwards. Turning the setting off does not stop it.
#[tokio::test]
async fn a_start_during_a_silent_install_ends_and_asks_for_the_new_version() {
    for (word, asks) in [("quit", true), ("restart", false)] {
        for is_automatic in [true, false] {
            let mut world = World::new().await;
            world.began(word, "1.1.0", SECONDS);
            world.programs.is_held = true;
            world.is_automatic = is_automatic;
            assert_eq!(world.launches().await, Launch::Ends, "{word}");
            assert_eq!(world.note().is_file(), asks, "{word}");
            assert!(world.started().is_empty());
        }
    }
}

#[tokio::test]
async fn the_app_opens_when_a_silent_installer_cannot_be_asked() {
    let mut world = World::new().await;
    world.began("quit", "1.1.0", SECONDS);
    world.programs.is_held = true;
    std::fs::create_dir(world.note()).unwrap();
    assert_eq!(world.launches().await, Launch::Opens);
}

/// Only one installer may run, so beside one that hangs there is nothing to start and nothing to ask.
#[tokio::test]
async fn the_app_opens_beside_a_silent_installer_that_hangs() {
    for word in ["quit", "restart"] {
        let mut world = World::new().await;
        world.began(word, "1.1.0", TOO_LONG);
        world.programs.is_held = true;
        std::fs::write(world.note(), "").unwrap();
        assert_eq!(world.launches().await, Launch::Opens, "{word}");
        assert!(world.started().is_empty());
        assert_eq!(world.record().get("triedAtLaunch"), None);
        assert!(world.note().is_file());
    }
}

#[tokio::test]
async fn no_second_installer_starts_just_after_the_first() {
    for word in ["quit", "restart"] {
        let mut world = World::new().await;
        world.began(word, "1.1.0", SECONDS);
        // Its installer failed. The note would open the app after a later quit.
        std::fs::write(world.note(), "").unwrap();
        assert_eq!(world.launches().await, Launch::Opens, "{word}");
        assert!(world.started().is_empty());
        assert_eq!(world.record().get("triedAtLaunch"), None);
        assert!(!world.note().exists());
    }
}

#[tokio::test]
async fn the_app_opens_after_a_silent_install_whose_package_is_gone() {
    for age in [SECONDS, TOO_LONG] {
        let mut world = World::new().await;
        world.began("quit", "1.1.0", age);
        std::fs::remove_file(world.pending().join(NAME)).unwrap();
        world.programs.is_held = true;
        assert_eq!(world.launches().await, Launch::Opens);
        assert!(world.started().is_empty() && !world.note().exists());
    }
}

#[tokio::test]
async fn a_later_start_installs_what_the_end_of_the_app_did_not() {
    let mut world = World::new().await;
    world.began("quit", "1.1.0", TOO_LONG);
    assert_eq!(world.launches().await, Launch::Ends);
    assert_eq!(world.record()["trigger"]["word"], "launch");
}
