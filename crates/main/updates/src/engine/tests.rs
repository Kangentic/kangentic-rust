//! A whole update with a server in memory, real files and programs that only note what they were asked.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::Mutex;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kangentic_pty_lifecycle::main_thread::TokioTasks;
use sha2::{Digest as _, Sha512};
use tokio::task::LocalSet;
use url::Url;

use super::*;
use crate::install::Ended;
use crate::install::fake::FakePrograms;
use crate::net::{Answer, Body, Lost, REFUSED};

/// Files by their address, without the query. What is not there answers 404.
#[derive(Default)]
struct Server {
    files: Mutex<HashMap<String, (u16, Vec<u8>)>>,
    asked: Mutex<Vec<String>>,
    /// How often nobody listens yet.
    refuses: Mutex<u32>,
}

impl Server {
    fn has(&self, url: &str, body: impl Into<Vec<u8>>) {
        self.answers(url, 200, body);
    }

    fn answers(&self, url: &str, status: u16, body: impl Into<Vec<u8>>) {
        let mut files = self.files.lock().unwrap();
        files.insert(url.to_owned(), (status, body.into()));
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

struct Pieces(VecDeque<Vec<u8>>);

#[async_trait]
impl Body for Pieces {
    async fn piece(&mut self) -> Result<Option<Vec<u8>>, Lost> {
        Ok(self.0.pop_front())
    }
}

#[async_trait]
impl Net for Server {
    async fn get(&self, url: &Url, _accept: Option<&str>) -> Result<Answer, Lost> {
        {
            let mut refuses = self.refuses.lock().unwrap();
            if *refuses > 0 {
                *refuses -= 1;
                return Err(REFUSED);
            }
        }
        let mut plain = url.clone();
        plain.set_query(None);
        self.asked.lock().unwrap().push(plain.to_string());
        let found = self.files.lock().unwrap().get(plain.as_str()).cloned();
        let (status, body) = found.unwrap_or((404, Vec::new()));
        let pieces = body.chunks(3).map(<[u8]>::to_vec).collect();
        Ok(Answer {
            status,
            body: Box::new(Pieces(pieces)),
        })
    }
}

const PLACE: &str = "http://127.0.0.1:1/";
const PACKAGE: &[u8] = b"the new package";

fn hash(bytes: &[u8]) -> String {
    STANDARD.encode(Sha512::digest(bytes))
}

fn feed(version: &str, name: &str, bytes: &[u8]) -> String {
    let hash = hash(bytes);
    format!(
        "version: {version}\nfiles:\n  - url: '{name}'\n    sha512: '{hash}'\n    size: 1\nreleaseNotes: 'New'\nreleaseDate: '2027-01-02T00:00:00.000Z'\n"
    )
}

struct World {
    folder: tempfile::TempDir,
    server: Arc<Server>,
    programs: Arc<FakePrograms>,
    system: Platform,
    processor: &'static str,
    events: Rc<RefCell<Vec<String>>>,
    /// What the updater makes of the setting inside the event of a download.
    is_automatic: Rc<Cell<Option<bool>>>,
    ends: Rc<RefCell<Vec<After>>>,
}

impl World {
    fn new(system: Platform, programs: FakePrograms) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let place = format!("provider: generic\nurl: {PLACE}\nupdaterCacheDirName: app-updater\n");
        std::fs::write(folder.path().join(PLACE_FILE), place).unwrap();
        std::fs::write(folder.path().join(KIND_FILE), "deb").unwrap();
        Self {
            folder,
            server: Arc::default(),
            programs: Arc::new(programs),
            system,
            processor: "x86_64",
            events: Rc::default(),
            is_automatic: Rc::default(),
            ends: Rc::default(),
        }
    }

    /// Linux with everything it needs, and version 2 on the server.
    fn with_update() -> Self {
        let programs = FakePrograms {
            has: ["pkexec", "dpkg"].into(),
            user: 1000,
            ..FakePrograms::default()
        };
        let world = Self::new(Platform::Linux, programs);
        world.release("latest-linux.yml", "app_2_amd64.deb");
        world
    }

    fn release(&self, feed_name: &str, name: &str) {
        let text = feed("2.0.0", name, PACKAGE);
        self.server.has(&format!("{PLACE}{feed_name}"), text);
        self.server.has(&format!("{PLACE}{name}"), PACKAGE);
    }

    fn pending(&self) -> PathBuf {
        self.folder.path().join("caches/app-updater/pending")
    }

    fn program(&self) -> PathBuf {
        self.folder.path().join("App.app/Contents/MacOS/app")
    }

    fn engine(&self) -> Rc<Engine> {
        let engine = Engine::new(EngineParts {
            here: Here {
                version: "1.0.0".to_owned(),
                system: self.system,
                processor: self.processor,
                kernel: "22.0.0".to_owned(),
                program: self.program(),
                resources: self.folder.path().to_owned(),
                caches: Some(self.folder.path().join("caches")),
                title: "The App".to_owned(),
                package: None,
            },
            net: Arc::clone(&self.server) as Arc<dyn Net>,
            programs: Arc::clone(&self.programs) as Arc<dyn Programs>,
            runtime: Handle::current(),
            tasks: Rc::new(TokioTasks),
        });
        let events = Rc::clone(&self.events);
        let (is_automatic, told) = (Rc::clone(&self.is_automatic), Rc::downgrade(&engine));
        engine.tells(Rc::new(move |event| {
            if let (UpdateEvent::Downloaded { .. }, Some(installs)) = (&event, is_automatic.get())
                && let Some(engine) = told.upgrade()
            {
                engine.set_installs_on_quit(installs);
            }
            let event = match event {
                UpdateEvent::Checking => "checking".to_owned(),
                UpdateEvent::NotAvailable => "none".to_owned(),
                UpdateEvent::Available { version, .. } => format!("available {version}"),
                UpdateEvent::Downloaded {
                    version,
                    release_notes,
                    ..
                } => format!("downloaded {version} {release_notes:?}"),
                UpdateEvent::Unpacked => "unpacked".to_owned(),
                UpdateEvent::Error(error) => format!("error {}", error.error().message),
            };
            events.borrow_mut().push(event);
        }));
        let ends = Rc::clone(&self.ends);
        engine.ends_with(Rc::new(move |after| ends.borrow_mut().push(after)));
        engine
    }

    fn events(&self) -> Vec<String> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    async fn ended(&self) -> Vec<After> {
        for _ in 0..200 {
            if !self.ends.borrow().is_empty() || !self.events.borrow().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        std::mem::take(&mut *self.ends.borrow_mut())
    }
}

const GOT: &str = "downloaded 2.0.0 Some(Text(\"New\"))";

async fn updated(engine: &Rc<Engine>) -> Result<(), String> {
    engine.check_for_updates().await?;
    engine.download_update().await
}

#[tokio::test]
async fn an_update_is_found_downloaded_once_and_installed() {
    LocalSet::new()
        .run_until(async {
            let world = World::with_update();
            let engine = world.engine();
            assert!(!engine.waits_for_the_end());
            updated(&engine).await.unwrap();
            assert_eq!(world.events(), ["checking", "available 2.0.0", GOT]);
            let kept = world.pending().join("app_2_amd64.deb");
            assert_eq!(std::fs::read(&kept).unwrap(), PACKAGE);

            // The next run of the app has it already.
            let asked = world.server.asked();
            assert_eq!(asked.len(), 2);
            let again = world.engine();
            updated(&again).await.unwrap();
            assert_eq!(world.server.asked().len(), 1);
            world.events();

            again.quit_and_install();
            // A second click while the password is asked for changes nothing.
            again.quit_and_install();
            assert_eq!(world.ended().await, [After::StartsAgain]);
            let asked = world.programs.asked();
            assert_eq!(asked.len(), 1);
            assert!(asked[0].contains("dpkg -i "), "{asked:?}");
        })
        .await;
}

#[tokio::test]
async fn an_older_or_the_same_version_is_none() {
    LocalSet::new()
        .run_until(async {
            for version in ["1.0.0", "0.9.0"] {
                let world = World::with_update();
                let text = feed(version, "app.deb", PACKAGE);
                world.server.has(&format!("{PLACE}latest-linux.yml"), text);
                let engine = world.engine();
                engine.check_for_updates().await.unwrap();
                assert_eq!(world.events(), ["checking", "none"]);
                let refused = engine.download_update().await.unwrap_err();
                assert_eq!(refused, "Please check update first");
            }
        })
        .await;
}

#[tokio::test]
async fn a_package_with_another_hash_is_thrown_away() {
    LocalSet::new()
        .run_until(async {
            let world = World::with_update();
            world
                .server
                .has(&format!("{PLACE}app_2_amd64.deb"), "another");
            let engine = world.engine();
            let refused = updated(&engine).await.unwrap_err();
            let expected = format!(
                "sha512 checksum mismatch, expected {}, got {}",
                hash(PACKAGE),
                hash(b"another")
            );
            assert_eq!(refused, expected);
            assert_eq!(std::fs::read_dir(world.pending()).unwrap().count(), 0);
            engine.quit_and_install();
            let events = world.events();
            assert!(events[2].starts_with("error sha512 checksum mismatch"));
            assert!(events[3].starts_with("error No update filepath provided"));
            assert!(!engine.waits_for_the_end());
            assert_eq!(world.programs.asked(), [""; 0]);
        })
        .await;
}

#[tokio::test]
async fn a_newer_release_takes_the_place_of_a_kept_package() {
    LocalSet::new()
        .run_until(async {
            let world = World::with_update();
            updated(&world.engine()).await.unwrap();
            let text = feed("3.0.0", "app_3_amd64.deb", b"newer");
            world.server.has(&format!("{PLACE}latest-linux.yml"), text);
            world
                .server
                .has(&format!("{PLACE}app_3_amd64.deb"), "newer");
            updated(&world.engine()).await.unwrap();
            assert!(!world.pending().join("app_2_amd64.deb").exists());
            let kept = std::fs::read(world.pending().join("app_3_amd64.deb"));
            assert_eq!(kept.unwrap(), b"newer");
        })
        .await;
}

#[tokio::test]
async fn an_rpm_for_arm_is_taken_on_such_a_computer_and_a_lost_one_is_told() {
    LocalSet::new()
        .run_until(async {
            let world = World {
                processor: "aarch64",
                ..World::with_update()
            };
            std::fs::write(world.folder.path().join(KIND_FILE), "rpm").unwrap();
            let name = "app-2.arm64.rpm";
            let text = feed("2.0.0", name, PACKAGE);
            let url = format!("{PLACE}latest-linux-arm64.yml");
            world.server.has(&url, text);
            let engine = world.engine();
            let lost = updated(&engine).await.unwrap_err();
            let known = format!("Cannot download \"{PLACE}{name}\", status 404: ");
            assert_eq!(lost, known);
            world.server.has(&format!("{PLACE}{name}"), PACKAGE);
            updated(&engine).await.unwrap();
            assert!(world.pending().join(name).is_file());
        })
        .await;
}

/// The home folder takes the deb on every system, and the package manager the kind that it installed.
#[tokio::test]
async fn an_rpm_system_takes_the_deb_for_the_home_folder_and_opens_again_without_an_install() {
    LocalSet::new()
        .run_until(async {
            let world = World::with_update();
            // What a version in the home folder says of itself is of the deb that it came in.
            std::fs::write(world.folder.path().join(KIND_FILE), "deb").unwrap();
            let (deb, rpm) = ("app_2_amd64.deb", "app-2.x86_64.rpm");
            let text = format!(
                "version: 2.0.0\nfiles:\n  - url: {deb}\n    sha512: {0}\n  - url: {rpm}\n    sha512: {0}\n",
                hash(PACKAGE)
            );
            world.server.has(&format!("{PLACE}latest-linux.yml"), text);
            world.server.has(&format!("{PLACE}{rpm}"), PACKAGE);
            for (is_for_home, name) in [(true, deb), (false, rpm)] {
                let engine = world.engine();
                engine.download_for_home(is_for_home);
                updated(&engine).await.unwrap();
                assert!(world.pending().join(name).is_file(), "{name}");
                if !is_for_home {
                    // The file beside the version still says deb, and dpkg would refuse the package.
                    world.events();
                    engine.quit_and_install();
                    assert_eq!(world.ended().await, [After::StartsAgain]);
                    let asked = world.programs.asked();
                    assert_eq!(asked.len(), 1, "{asked:?}");
                    assert!(asked[0].contains("zypper --non-interactive"), "{asked:?}");
                }
            }
            let engine = world.engine();
            engine.start_again();
            assert_eq!(world.ends.take(), [After::StartsAgain]);
            assert!(world.programs.asked().is_empty());
        })
        .await;
}

#[tokio::test]
async fn a_feed_without_an_end_is_given_up() {
    let net = Server::default();
    let endless = vec![b' '; 10 * 1024 * 1024 + 1];
    net.has(&format!("{PLACE}latest.yml"), endless);
    let place = crate::feed::Place::Folder(Url::parse(PLACE).unwrap());
    let refused = latest(&net, &place, "latest.yml", "1").await.unwrap_err();
    assert!(
        refused.message.contains("The update info does not end"),
        "{refused}"
    );
}

/// The app can end while the server or the installer is at work.
#[tokio::test]
async fn an_app_that_is_gone_hears_nothing_more() {
    LocalSet::new()
        .run_until(async {
            let world = World::with_update();
            let engine = world.engine();
            let check = engine.check_for_updates();
            drop(engine);
            check.await.unwrap();
            assert_eq!(world.events(), ["checking"]);

            let engine = world.engine();
            updated(&engine).await.unwrap();
            world.events();
            engine.quit_and_install();
            drop(engine);
            for _ in 0..200 {
                if !world.programs.asked.lock().unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            assert_eq!(*world.ends.borrow(), []);
            assert_eq!(world.events(), [""; 0]);
        })
        .await;
}

/// A kept package is used only while its hash is still that of the release.
#[tokio::test]
async fn a_kept_package_that_was_changed_is_downloaded_again() {
    LocalSet::new()
        .run_until(async {
            let world = World::with_update();
            updated(&world.engine()).await.unwrap();
            let kept = world.pending().join("app_2_amd64.deb");
            std::fs::write(&kept, "changed").unwrap();
            updated(&world.engine()).await.unwrap();
            assert_eq!(std::fs::read(&kept).unwrap(), PACKAGE);
            assert_eq!(world.server.asked().len(), 4);
        })
        .await;
}

#[tokio::test]
async fn a_denied_password_leaves_the_app_and_can_be_tried_again() {
    LocalSet::new()
        .run_until(async {
            let denied = Ended {
                code: Some(126),
                ..Ended::default()
            };
            let world = World::new(
                Platform::Linux,
                FakePrograms {
                    has: ["pkexec", "dpkg"].into(),
                    user: 1000,
                    ends: [("pkexec", denied)].into(),
                    ..FakePrograms::default()
                },
            );
            world.release("latest-linux.yml", "app_2_amd64.deb");
            let engine = world.engine();
            updated(&engine).await.unwrap();
            for _ in 0..2 {
                world.events();
                engine.quit_and_install();
                assert_eq!(world.ended().await, []);
                let known = "error Command pkexec exited with code 126";
                assert_eq!(world.events(), [known]);
            }
        })
        .await;
}

fn signed(world: &World, new: &str) -> HashMap<PathBuf, String> {
    [
        (world.program(), "One".to_owned()),
        (world.pending().join("App-Setup-2.exe"), new.to_owned()),
    ]
    .into()
}

fn on_windows(new: &str) -> World {
    let world = World::new(Platform::Windows, FakePrograms::default());
    let programs = FakePrograms {
        signers: signed(&world, new),
        ..FakePrograms::default()
    };
    world.release("latest.yml", "App-Setup-2.exe");
    World {
        programs: Arc::new(programs),
        ..world
    }
}

#[tokio::test]
async fn windows_never_offers_a_package_of_another_signer() {
    LocalSet::new()
        .run_until(async {
            let world = on_windows("Two");
            let engine = world.engine();
            let refused = updated(&engine).await.unwrap_err();
            assert!(refused.contains("not signed by the application owner"));
            let events = world.events();
            assert!(!events.contains(&GOT.to_owned()), "{events:?}");
            engine.install_at_the_end();
            assert_eq!(world.programs.asked(), [""; 0]);
        })
        .await;
}

#[tokio::test]
async fn the_end_of_the_app_installs_what_waits_when_the_setting_says_so() {
    LocalSet::new()
        .run_until(async {
            let world = on_windows("One");
            let engine = world.engine();
            updated(&engine).await.unwrap();
            engine.set_installs_on_quit(false);
            engine.install_at_the_end();
            assert_eq!(world.programs.asked(), [""; 0]);
            engine.set_installs_on_quit(true);
            assert!(engine.waits_for_the_end());
            engine.install_at_the_end();
            // The app does not come back, and the installer starts once.
            engine.install_at_the_end();
            let asked = world.programs.asked();
            assert_eq!(asked.len(), 1, "{asked:?}");
            let installer = asked[0].strip_prefix("start ").unwrap();
            let installer = installer.strip_suffix("|--updated|/S").unwrap();
            // As paths, because a test may write the parts of one another way.
            let expected = world.pending().join("App-Setup-2.exe");
            assert_eq!(Path::new(installer), expected);
        })
        .await;
}

#[tokio::test]
async fn an_installer_that_does_not_start_at_the_end_is_told() {
    LocalSet::new()
        .run_until(async {
            let world = on_windows("One");
            let programs = FakePrograms {
                signers: signed(&world, "One"),
                starts_nothing: true,
                ..FakePrograms::default()
            };
            let world = World {
                programs: Arc::new(programs),
                ..world
            };
            let engine = world.engine();
            updated(&engine).await.unwrap();
            world.events();
            engine.install_at_the_end();
            let events = world.events();
            assert_eq!(events.len(), 1, "{events:?}");
            assert!(events[0].starts_with("error "), "{events:?}");
        })
        .await;
}

#[tokio::test]
async fn an_update_that_macos_cannot_unpack_is_never_installed() {
    LocalSet::new()
        .run_until(async {
            let full = Ended {
                code: Some(1),
                errors: "ditto: No space left on device".to_owned(),
                ..Ended::default()
            };
            let programs = FakePrograms {
                ends: [("/usr/bin/ditto", full)].into(),
                ..FakePrograms::default()
            };
            let world = World::new(Platform::MacOs, programs);
            world.release("latest-mac.yml", "App-2-x64-mac.zip");
            let engine = world.engine();
            let refused = updated(&engine).await.unwrap_err();
            assert!(refused.starts_with("Cannot unpack the update"), "{refused}");
            assert!(!engine.waits_for_the_end());
        })
        .await;
}

/// macOS with version 2 on the server, which can be unpacked.
fn on_macos() -> World {
    let own = Ended {
        code: Some(0),
        output: "designated => identifier \"com.example.app\"".to_owned(),
        errors: String::new(),
    };
    let programs = FakePrograms {
        ends: [("/usr/bin/codesign", own)].into(),
        leaves: Some(Box::new(|name, words| {
            if name == "/usr/bin/ditto" {
                std::fs::create_dir(Path::new(&words[3]).join("App.app")).unwrap();
            }
        })),
        ..FakePrograms::default()
    };
    let world = World::new(Platform::MacOs, programs);
    world.release("latest-mac.yml", "App-2-x64-mac.zip");
    world
}

/// The user turned the automatic updates off, so nothing is unpacked that may never be used.
#[tokio::test]
async fn macos_unpacks_at_the_click_when_updates_are_not_automatic() {
    LocalSet::new()
        .run_until(async {
            let world = on_macos();
            let engine = world.engine();
            engine.set_installs_on_quit(false);
            updated(&engine).await.unwrap();
            assert_eq!(world.programs.asked(), [""; 0]);
            world.events();
            // Turned on again, it is still not there for the end of the app.
            engine.set_installs_on_quit(true);
            assert!(!engine.waits_for_the_end());
            engine.set_installs_on_quit(false);
            engine.quit_and_install();
            assert_eq!(world.ended().await, [After::Ends]);
            let asked = world.programs.asked();
            assert!(asked[0].starts_with("/usr/bin/ditto|"), "{asked:?}");
            let last = asked.last().unwrap();
            assert!(last.starts_with("start /bin/sh|"), "{asked:?}");
        })
        .await;
}

/// The folder is emptied for a new download, so an older one that waits is gone with it.
#[tokio::test]
async fn an_update_whose_successor_does_not_arrive_is_not_installed() {
    LocalSet::new()
        .run_until(async {
            let world = on_windows("One");
            let engine = world.engine();
            updated(&engine).await.unwrap();
            assert!(engine.waits_for_the_end());
            let text = feed("3.0.0", "App-Setup-3.exe", b"newer");
            world.server.has(&format!("{PLACE}latest.yml"), text);
            updated(&engine).await.unwrap_err();
            assert!(!engine.waits_for_the_end());
            engine.quit_and_install();
            assert_eq!(world.programs.asked(), [""; 0]);
            let last = world.events().pop().unwrap();
            assert!(last.contains("No update filepath provided"), "{last}");
        })
        .await;
}

/// The installer reads the package as long as it asks for the password.
#[tokio::test]
async fn no_download_empties_the_folder_while_an_update_is_installed() {
    LocalSet::new()
        .run_until(async {
            let world = World::with_update();
            let engine = world.engine();
            updated(&engine).await.unwrap();
            world.server.asked();
            engine.quit_and_install();
            engine.download_update().await.unwrap_err();
            assert_eq!(world.server.asked(), [""; 0]);
            assert!(world.pending().join("app_2_amd64.deb").is_file());
        })
        .await;
}

/// The click comes right after the download was asked for, before that has done anything.
#[tokio::test]
async fn a_click_that_is_first_keeps_the_download_from_beginning() {
    LocalSet::new()
        .run_until(async {
            let world = World::with_update();
            let engine = world.engine();
            updated(&engine).await.unwrap();
            world.server.asked();
            world.events();
            let download = engine.download_update();
            engine.quit_and_install();
            let refused = download.await.unwrap_err();
            assert_eq!(refused, "An update is being installed");
            assert_eq!(world.ended().await, [After::StartsAgain]);
            assert_eq!(world.server.asked(), [""; 0]);
        })
        .await;
}

/// Two systems and how the last of their programs begins.
fn with_an_end() -> [(World, &'static str); 2] {
    [
        (on_windows("One"), "start "),
        (on_macos(), "start /bin/sh|"),
    ]
}

/// Automatic updates were turned on after the download. The updater then asks for it once more, and says so in the event.
#[tokio::test]
async fn an_update_that_is_announced_again_is_installed_at_the_end() {
    LocalSet::new()
        .run_until(async {
            for (world, start) in with_an_end() {
                let engine = world.engine();
                engine.set_installs_on_quit(false);
                updated(&engine).await.unwrap();
                assert!(!engine.waits_for_the_end());
                world.events();
                world.server.asked();
                world.is_automatic.set(Some(true));
                engine.download_update().await.unwrap();
                assert_eq!(world.events()[0], GOT);
                // The package was there.
                assert_eq!(world.server.asked(), [""; 0]);
                assert!(engine.waits_for_the_end());
                engine.install_at_the_end();
                let last = world.programs.asked().pop().unwrap();
                assert!(last.starts_with(start), "{last}");
            }
        })
        .await;
}

/// The page shows the button all the time while the package is looked at once more.
#[tokio::test]
async fn a_click_while_an_update_is_announced_again_installs_it_once() {
    LocalSet::new()
        .run_until(async {
            let linux = (World::with_update(), "pkexec");
            for (world, start) in with_an_end().into_iter().chain([linux]) {
                for is_automatic in [true, false] {
                    let engine = world.engine();
                    engine.set_installs_on_quit(false);
                    updated(&engine).await.unwrap();
                    world.events();
                    world.programs.asked();
                    world.is_automatic.set(Some(is_automatic));
                    let clicks = Rc::clone(&engine);
                    let click = async {
                        while !clicks.is_known_already.get() {
                            tokio::task::yield_now().await;
                        }
                        clicks.quit_and_install();
                        clicks.quit_and_install();
                    };
                    let (ended, ()) = tokio::join!(engine.download_update(), click);
                    ended.unwrap();
                    world.events();
                    assert_eq!(world.ended().await.len(), 1);
                    let asked = world.programs.asked();
                    let installs = asked.iter().filter(|asked| asked.starts_with(start));
                    assert_eq!(installs.count(), 1, "{asked:?}");
                    // Nothing is left for the end.
                    assert!(!engine.waits_for_the_end());
                }
            }
        })
        .await;
}

/// It would restart the app at some later hour, when another download arrives.
#[tokio::test]
async fn a_click_during_a_download_that_fails_is_forgotten() {
    LocalSet::new()
        .run_until(async {
            let world = on_windows("One");
            let engine = world.engine();
            updated(&engine).await.unwrap();
            let package = format!("{PLACE}App-Setup-2.exe");
            world.server.answers(&package, 503, "");
            std::fs::remove_file(world.pending().join("App-Setup-2.exe")).unwrap();
            let clicks = Rc::clone(&engine);
            let click = async {
                while !clicks.is_known_already.get() {
                    tokio::task::yield_now().await;
                }
                clicks.quit_and_install();
            };
            let (ended, ()) = tokio::join!(engine.download_update(), click);
            ended.unwrap_err();
            world.server.has(&package, PACKAGE);
            engine.download_update().await.unwrap();
            assert_eq!(world.programs.asked(), [""; 0]);
            assert!(engine.waits_for_the_end());
        })
        .await;
}

/// The window was closed right after the page told of the update, and nobody asks a second time.
#[tokio::test]
async fn an_end_that_came_too_early_on_macos_is_told_when_the_update_is_unpacked() {
    LocalSet::new()
        .run_until(async {
            // Whether it can be unpacked, whether somebody clicked too, and whether the end is told.
            for (unpacks, clicks, tells) in [
                (true, false, true),
                (true, true, false),
                (false, false, false),
            ] {
                let world = on_macos();
                let fails = FakePrograms {
                    ends: [("/usr/bin/ditto", Ended::default())].into(),
                    ..FakePrograms::default()
                };
                let world = if unpacks {
                    world
                } else {
                    World {
                        programs: Arc::new(fails),
                        ..world
                    }
                };
                let engine = world.engine();
                let told = Rc::new(Cell::new(false));
                let listens = |engine: &Engine| {
                    let told = Rc::clone(&told);
                    engine.once_ready(move || told.set(true));
                };
                engine.check_for_updates().await.unwrap();
                // Nothing is there yet.
                listens(&engine);
                assert!(engine.once_ready.borrow().is_none());
                let close = async {
                    while !world.events.borrow().iter().any(|event| event == GOT) {
                        tokio::task::yield_now().await;
                    }
                    assert!(!engine.waits_for_the_end());
                    listens(&engine);
                    if clicks {
                        engine.quit_and_install();
                    }
                };
                let (ended, ()) = tokio::join!(engine.download_update(), close);
                assert_eq!(ended.is_ok(), unpacks);
                assert_eq!(told.get(), tells);
                assert_eq!(engine.waits_for_the_end(), unpacks && !clicks);
                // Later there is nothing to wait for.
                listens(&engine);
                assert!(engine.once_ready.borrow().is_none());
            }
        })
        .await;
}

/// The window was closed while the update was downloaded. The core goes on without it, and would keep the update for days.
#[tokio::test]
async fn an_end_that_came_during_the_download_is_told_when_the_update_is_there() {
    LocalSet::new()
        .run_until(async {
            // Whether it arrives, whether the setting is turned off meanwhile, and whether the end is told.
            for (arrives, is_automatic) in [(true, true), (true, false), (false, true)] {
                for (world, _) in with_an_end() {
                    let engine = world.engine();
                    engine.check_for_updates().await.unwrap();
                    if !arrives {
                        world.server.files.lock().unwrap().clear();
                    }
                    world.is_automatic.set(Some(is_automatic));
                    let (told, listens) = (Rc::new(Cell::new(false)), Rc::downgrade(&engine));
                    let download = engine.download_update();
                    let says = Rc::clone(&told);
                    engine.once_ready(move || {
                        says.set(listens.upgrade().unwrap().waits_for_the_end());
                    });
                    assert!(!told.get());
                    assert_eq!(download.await.is_ok(), arrives);
                    assert_eq!(told.get(), arrives && is_automatic);
                    assert!(engine.once_ready.borrow().is_none());
                }
            }
        })
        .await;
}

#[tokio::test]
async fn a_restart_on_macos_waits_until_the_update_is_unpacked() {
    LocalSet::new()
        .run_until(async {
            let world = on_macos();
            let engine = world.engine();
            engine.check_for_updates().await.unwrap();
            // The updater offers the restart as soon as it hears of the download.
            let clicks = Rc::downgrade(&engine);
            let download = engine.download_update();
            let click = async {
                loop {
                    if world.events.borrow().iter().any(|event| event == GOT) {
                        clicks.upgrade().unwrap().quit_and_install();
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            };
            let (ended, ()) = tokio::join!(download, click);
            ended.unwrap();
            assert_eq!(world.events().last().map(String::as_str), Some("unpacked"));
            assert_eq!(world.ended().await, [After::Ends]);
            let started = world.programs.asked().pop().unwrap();
            assert!(started.starts_with("start /bin/sh|"), "{started}");
        })
        .await;
}

#[tokio::test]
async fn two_questions_for_a_download_get_one() {
    LocalSet::new()
        .run_until(async {
            let world = World::with_update();
            let engine = world.engine();
            engine.check_for_updates().await.unwrap();
            let (one, two) = tokio::join!(engine.download_update(), engine.download_update());
            assert_eq!((one, two), (Ok(()), Ok(())));
            assert_eq!(world.server.asked().len(), 2);
        })
        .await;
}

#[tokio::test]
async fn a_server_that_fails_is_told_apart_from_a_release_without_a_feed() {
    LocalSet::new()
        .run_until(async {
            let world = World::new(Platform::Linux, FakePrograms::default());
            let engine = world.engine();
            let missing = engine.check_for_updates().await.unwrap_err();
            let known = "Cannot find channel \"latest-linux.yml\" update info: HttpError: 404 ";
            assert!(missing.starts_with(known), "{missing}");
            assert!(!missing.contains("noCache"), "{missing}");
            let url = format!("{PLACE}latest-linux.yml");
            world.server.answers(&url, 503, "");
            let down = engine.check_for_updates().await.unwrap_err();
            assert!(down.starts_with("503 "), "{down}");
        })
        .await;
}

/// A server in between keeps an answer by its address. With the same one it would give out an old feed.
#[tokio::test]
async fn two_questions_at_the_same_time_have_different_addresses() {
    let engine = World::with_update().engine();
    for number in ["0", "1", "2"] {
        let mark = engine.mark();
        let time = mark.strip_suffix(number).unwrap();
        assert!(u64::from_str_radix(time, 16).unwrap() > 0);
    }
}

#[tokio::test(start_paused = true)]
async fn a_server_that_just_starts_is_asked_again() {
    let net = Server::default();
    net.has(&format!("{PLACE}latest.yml"), feed("2.0.0", "a.exe", b"a"));
    let place = crate::feed::Place::Folder(Url::parse(PLACE).unwrap());
    *net.refuses.lock().unwrap() = 3;
    let found = latest(&net, &place, "latest.yml", "1").await.unwrap();
    assert_eq!(found.release.version, "2.0.0");
    *net.refuses.lock().unwrap() = 4;
    let refused = latest(&net, &place, "latest.yml", "1").await.unwrap_err();
    assert_eq!(refused, Fault::from(REFUSED));
}

#[tokio::test]
async fn github_names_the_release_that_counts() {
    let net = Server::default();
    let releases = "https://github.com/somebody/app/releases";
    let place = crate::feed::Place::GitHub {
        owner: "somebody".to_owned(),
        repo: "app".to_owned(),
    };
    let asked = || latest(&net, &place, "latest.yml", "1");
    let missing = asked().await.unwrap_err();
    let code = Some("ERR_UPDATER_LATEST_VERSION_NOT_FOUND");
    assert_eq!(missing.code.as_deref(), code);
    assert!(missing.message.contains("HttpError: 404"), "{missing}");

    net.has(&format!("{releases}/latest"), r#"{"tag_name":"v2.0.0"}"#);
    let without = asked().await.unwrap_err();
    let known = format!(
        "Cannot find latest.yml in the latest release artifacts ({releases}/download/v2.0.0/latest.yml): HttpError: 404 "
    );
    assert!(without.message.starts_with(&known), "{without}");
    net.has(
        &format!("{releases}/download/v2.0.0/latest.yml"),
        feed("2.0.0", "a.exe", b"a"),
    );
    let found = asked().await.unwrap();
    assert_eq!(found.release.version, "2.0.0");
    assert_eq!(found.base.as_str(), format!("{releases}/download/v2.0.0/"));
    for broken in [r#"{"tag_name":"../../x"}"#, r#"{"tag_name":""}"#, "<html>"] {
        net.has(&format!("{releases}/latest"), broken);
        assert_eq!(asked().await.unwrap_err().code.as_deref(), code);
    }
}
