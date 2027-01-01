//! What the app's updater drives. The updater decides when to look and when to install, and this does it.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, Shared};
use kangentic_agent_common::Platform;
use kangentic_pty_lifecycle::main_thread::Tasks;
use kangentic_startup::updater::{RawReleaseNotes, UpdateEngine, UpdateEvent};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::choice::{choose, is_update};
use crate::download::{Cache, CheckedFile};
use crate::fault::Fault;
use crate::feed::{PLACE_FILE, Updates, feed_name};
use crate::install::{After, Installer, LinuxPackage, Prepared, Programs};
use crate::look::{Latest, latest};
use crate::net::Net;

/// The file in a Linux package that says which kind it is.
pub const KIND_FILE: &str = "package-type";

/// What does not change while the app runs.
#[derive(Debug, Clone)]
pub struct Here {
    pub version: String,
    pub system: Platform,
    /// As Rust calls it.
    pub processor: &'static str,
    pub kernel: String,
    /// The program that runs.
    pub program: PathBuf,
    /// The folder with the app's own files.
    pub resources: PathBuf,
    /// The user's folder for caches.
    pub caches: Option<PathBuf>,
    /// The app, in a prompt for the password.
    pub title: String,
    /// The package that an update on Linux is. `None` for the kind that this program came in.
    pub package: Option<LinuxPackage>,
}

/// What the engine works with.
pub struct EngineParts {
    pub here: Here,
    pub net: Arc<dyn Net>,
    pub programs: Arc<dyn Programs>,
    /// Runs what waits for the network or the disk.
    pub runtime: Handle,
    pub tasks: Rc<dyn Tasks>,
}

/// Hears what happens.
pub type Listener = Rc<dyn Fn(UpdateEvent)>;

/// How the app ends for an update.
pub type AppEnd = Rc<dyn Fn(After)>;

/// What a package knows of itself. It is read when the first check needs it.
#[derive(Debug, Clone)]
pub(crate) struct Own {
    pub updates: Updates,
    pub installer: Installer,
    pub cache: Cache,
}

struct Downloaded {
    version: String,
    file: CheckedFile,
    /// None on macOS as long as it is not unpacked.
    prepared: Option<Prepared>,
}

type Download = Shared<LocalBoxFuture<'static, Result<(), String>>>;

/// See the module. It lives on the thread of the updater.
pub struct Engine {
    this: Weak<Self>,
    parts: EngineParts,
    listener: OnceCell<Listener>,
    ends: OnceCell<AppEnd>,
    package: Cell<Option<LinuxPackage>>,
    found: RefCell<Option<Arc<Latest>>>,
    download: RefCell<Option<Download>>,
    downloaded: RefCell<Option<Downloaded>>,
    installs_on_quit: Cell<bool>,
    /// The package that is there is looked at once more, and announced again.
    is_known_already: Cell<bool>,
    /// The package is in use, so no download may empty its folder.
    is_installing: Cell<bool>,
    /// Somebody asked for the restart while it was not ready.
    installs_when_ready: Cell<bool>,
    /// Waits for macOS to have it unpacked.
    once_unpacked: RefCell<Option<Box<dyn FnOnce()>>>,
    questions: Cell<u64>,
}

fn stopped<T>(ended: Result<Result<T, Fault>, tokio::task::JoinError>) -> Result<T, Fault> {
    ended.unwrap_or_else(|_| Err(Fault::new("The update stopped")))
}

impl Engine {
    /// It does nothing before the updater asks.
    #[must_use]
    pub fn new(parts: EngineParts) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            parts,
            listener: OnceCell::new(),
            ends: OnceCell::new(),
            package: Cell::default(),
            found: RefCell::default(),
            download: RefCell::default(),
            downloaded: RefCell::default(),
            installs_on_quit: Cell::new(true),
            is_known_already: Cell::default(),
            is_installing: Cell::default(),
            installs_when_ready: Cell::default(),
            once_unpacked: RefCell::default(),
            questions: Cell::default(),
        })
    }

    /// Who hears what happens.
    pub fn tells(&self, listener: Listener) {
        // There is one updater.
        let _ = self.listener.set(listener);
    }

    /// What ends the app once an installer waits for that.
    pub fn ends_with(&self, ends: AppEnd) {
        // There is one app.
        let _ = self.ends.set(ends);
    }

    fn say(&self, event: UpdateEvent) {
        if let Some(listener) = self.listener.get() {
            listener(event);
        }
    }

    fn failed(&self, fault: &Fault) -> String {
        self.say(UpdateEvent::Error(fault.caught()));
        fault.message.clone()
    }

    /// Whether an update is there that is to be installed when the app ends.
    #[must_use]
    pub fn waits_for_the_end(&self) -> bool {
        self.for_the_end().is_some()
    }

    /// The app was asked to end while macOS still unpacks what is to be installed then. `then` runs once that is there, and
    /// never when it fails. Whoever asks last is the one that hears it. Nothing is kept when nothing is unpacked.
    pub fn once_unpacked(&self, then: impl FnOnce() + 'static) {
        let waits = self.downloaded.borrow();
        let waits = waits.as_ref().is_some_and(|it| it.prepared.is_none());
        if waits && self.download.borrow().is_some() && self.installs_on_quit.get() {
            self.once_unpacked.replace(Some(Box::new(then)));
        }
    }

    fn for_the_end(&self) -> Option<Prepared> {
        if !self.installs_on_quit.get() || self.is_installing.get() {
            return None;
        }
        self.downloaded.borrow().as_ref()?.prepared.clone()
    }

    /// Ends the app, as an installer asks for it.
    pub fn end_the_app(&self, after: After) {
        if let Some(ends) = self.ends.get() {
            ends(after);
        }
    }

    /// Installs what waits, without starting the app again. The app ends right after this.
    pub fn install_at_the_end(&self) {
        let Some(prepared) = self.for_the_end() else {
            return;
        };
        self.is_installing.set(true);
        tracing::info!("[UPDATER] Installing the update as the app ends");
        let installed = self.read_own().and_then(|own| {
            let programs = &*self.parts.programs;
            own.installer.install(programs, &prepared, false)
        });
        if let Err(fault) = installed {
            // Its text is for the updater, which sorts and counts it.
            self.failed(&fault);
        }
    }

    fn read_own(&self) -> Result<Own, Fault> {
        read_own(&self.here())
    }

    fn here(&self) -> Here {
        Here {
            package: self.package.get(),
            ..self.parts.here.clone()
        }
    }

    fn mark(&self) -> String {
        let question = self.questions.get();
        self.questions.set(question + 1);
        mark(question)
    }

    fn look(&self) -> JoinHandle<Result<Option<Latest>, Fault>> {
        let (here, net) = (self.here(), Arc::clone(&self.parts.net));
        let mark = self.mark();
        self.parts.runtime.spawn(async move {
            let place = read_own(&here)?.updates.place;
            let feed = feed_name(here.system, here.processor);
            let found = latest(&*net, &place, feed, &mark).await?;
            let needs = found.release.minimum_system_version.as_deref();
            let is_new = is_update(&here.version, &found.release.version, needs, &here.kernel)?;
            Ok(is_new.then_some(found))
        })
    }

    async fn download(self: Rc<Self>, found: Arc<Latest>) -> Result<(), String> {
        // The folder is emptied for the new one, and nothing of an older one is left to install.
        let before = self.downloaded.take();
        let is_known = before.is_some_and(|before| before.version == found.release.version);
        self.is_known_already.set(is_known);
        let got = stopped(self.fetch(Arc::clone(&found)).await);
        self.is_known_already.set(false);
        let (own, file, prepared) = match got {
            Ok(got) => got,
            Err(fault) => return Err(self.failed(&fault)),
        };
        let path = file.path().to_string_lossy().into_owned();
        self.downloaded.replace(Some(Downloaded {
            version: found.release.version.clone(),
            file: file.clone(),
            prepared,
        }));
        let release = &found.release;
        self.say(UpdateEvent::Downloaded {
            version: release.version.clone(),
            file: Some(path),
            release_notes: release.release_notes.clone().map(RawReleaseNotes::Text),
            release_date: release.release_date.clone(),
        });
        // Without the setting it is unpacked at the click. The updater has just said which it is.
        if !own.installer.unpacks() || !self.installs_on_quit.get() {
            return Ok(());
        }
        let programs = Arc::clone(&self.parts.programs);
        let unpacking = move || own.installer.prepare(&*programs, &file);
        let unpacked = self.parts.runtime.spawn_blocking(unpacking).await;
        let once_unpacked = self.once_unpacked.take();
        match stopped(unpacked) {
            Ok(prepared) => {
                if let Some(downloaded) = &mut *self.downloaded.borrow_mut() {
                    downloaded.prepared = Some(prepared);
                }
                self.say(UpdateEvent::Unpacked);
                // A restart that waits brings the app back, so it goes first.
                if let Some(then) = once_unpacked.filter(|_| !self.installs_when_ready.get()) {
                    then();
                }
                Ok(())
            }
            Err(fault) => Err(self.failed(&fault)),
        }
    }

    /// The package, and on Windows and Linux what is installed.
    #[expect(
        clippy::type_complexity,
        reason = "one caller takes the three apart at once"
    )]
    fn fetch(
        &self,
        found: Arc<Latest>,
    ) -> JoinHandle<Result<(Own, CheckedFile, Option<Prepared>), Fault>> {
        let here = self.here();
        let (net, programs) = (
            Arc::clone(&self.parts.net),
            Arc::clone(&self.parts.programs),
        );
        self.parts.runtime.spawn(async move {
            let own = read_own(&here)?;
            let processor = if here.processor == "aarch64" {
                "arm64"
            } else {
                "x64"
            };
            let files = found.release.files()?;
            let wanted = choose(&files, &found.base, own.installer.ending(), processor)?;
            let file = own.cache.get(&*net, &wanted).await?;
            if own.installer.unpacks() {
                return Ok((own, file, None));
            }
            let (installer, checked) = (own.installer.clone(), file.clone());
            let preparing =
                tokio::task::spawn_blocking(move || installer.prepare(&*programs, &checked));
            let prepared = stopped(preparing.await)?;
            Ok((own, file, Some(prepared)))
        })
    }
}

impl UpdateEngine for Engine {
    fn check_for_updates(&self) -> LocalBoxFuture<'static, Result<(), String>> {
        self.say(UpdateEvent::Checking);
        let (looking, this) = (self.look(), self.this.clone());
        Box::pin(async move {
            let found = stopped(looking.await);
            let Some(this) = this.upgrade() else {
                return Ok(());
            };
            match found {
                Ok(None) => this.say(UpdateEvent::NotAvailable),
                Ok(Some(found)) => {
                    let release = &found.release;
                    let (version, release_date) =
                        (release.version.clone(), release.release_date.clone());
                    let notes = release.release_notes.clone();
                    this.found.replace(Some(Arc::new(found)));
                    this.say(UpdateEvent::Available {
                        version,
                        release_notes: notes.map(RawReleaseNotes::Text),
                        release_date,
                    });
                }
                Err(fault) => return Err(this.failed(&fault)),
            }
            Ok(())
        })
    }

    /// A second question while the first one is still open gets the same answer.
    fn download_update(&self) -> LocalBoxFuture<'static, Result<(), String>> {
        if let Some(download) = &*self.download.borrow() {
            return Box::pin(download.clone());
        }
        if self.is_installing.get() {
            return Box::pin(std::future::ready(Err(no_download_now())));
        }
        let found = self.found.borrow().clone();
        let (Some(found), Some(this)) = (found, self.this.upgrade()) else {
            let text = self.failed(&Fault::new("Please check update first"));
            return Box::pin(std::future::ready(Err(text)));
        };
        let download: LocalBoxFuture<'static, _> = Box::pin(async move {
            // Somebody clicked before this began.
            if this.is_installing.get() {
                this.download.take();
                return Err(no_download_now());
            }
            // A click after a failed unpacking waits for the next download that arrives.
            let waited = this.installs_when_ready.get();
            let ended = Rc::clone(&this).download(found).await;
            this.download.take();
            if ended.is_err() {
                // A click during this one ends with it, or the app would restart at some later hour.
                this.installs_when_ready.set(waited);
            } else if this.installs_when_ready.take() {
                this.quit_and_install();
            }
            ended
        });
        let download = download.shared();
        self.download.replace(Some(download.clone()));
        Box::pin(download)
    }

    fn set_installs_on_quit(&self, installs: bool) {
        self.installs_on_quit.set(installs);
    }

    fn download_for_home(&self, is_for_home: bool) {
        let package = if is_for_home {
            LinuxPackage::Deb
        } else {
            LinuxPackage::Rpm
        };
        self.package.set(Some(package));
    }

    fn start_again(&self) {
        self.end_the_app(After::StartsAgain);
    }

    fn quit_and_install(&self) {
        if self.is_installing.get() {
            tracing::warn!("[UPDATER] The install has begun already");
            return;
        }
        if self.is_known_already.get() {
            self.installs_when_ready.set(true);
            return;
        }
        let ready = self.downloaded.borrow().as_ref().map(|downloaded| {
            let Downloaded { file, prepared, .. } = downloaded;
            (file.clone(), prepared.clone())
        });
        let Some((file, prepared)) = ready else {
            let fault = Fault::new("No update filepath provided, can't quit and install");
            // Its text is for the updater, which sorts and counts it.
            self.failed(&fault);
            return;
        };
        let is_unpacking = self.download.borrow().is_some();
        // Kept from 0.74.0: with the setting on, a click after a failed unpacking waits for the next download.
        if prepared.is_none() && (is_unpacking || self.installs_on_quit.get()) {
            self.installs_when_ready.set(true);
            return;
        }
        self.is_installing.set(true);
        let (here, programs) = (self.here(), Arc::clone(&self.parts.programs));
        let installing = self.parts.runtime.spawn_blocking(move || {
            let installer = read_own(&here)?.installer;
            let prepared = match prepared {
                Some(prepared) => prepared,
                None => installer.prepare(&*programs, &file)?,
            };
            installer.install(&*programs, &prepared, true)
        });
        let this = self.this.clone();
        self.parts.tasks.spawn(Box::pin(async move {
            let installed = stopped(installing.await);
            let Some(this) = this.upgrade() else {
                return;
            };
            match installed {
                Ok(after) => this.end_the_app(after),
                Err(fault) => {
                    this.is_installing.set(false);
                    // Its text is for the updater, which sorts and counts it.
                    this.failed(&fault);
                }
            }
        }));
    }
}

/// The folder of the package would be emptied under the installer.
fn no_download_now() -> String {
    tracing::info!("[UPDATER] No download while an update is installed");
    "An update is being installed".to_owned()
}

/// Another word for each question, so that no server between here and there answers with an old feed.
pub(crate) fn mark(question: u64) -> String {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    format!("{:x}{question:x}", since.unwrap_or_default().as_millis())
}

pub(crate) fn read_own(here: &Here) -> Result<Own, Fault> {
    let read = |name: &str| {
        std::fs::read_to_string(here.resources.join(name))
            .map_err(|error| Fault::of_system(&format!("Cannot read {name}"), &error))
    };
    let updates = Updates::read(&read(PLACE_FILE)?)?;
    let caches = here.caches.as_deref();
    let caches = caches.ok_or_else(|| Fault::new("This user has no folder for caches"))?;
    let cache = Cache::new(caches, &updates.cache_folder);
    let installer = match here.system {
        Platform::Windows => Installer::Windows {
            program: here.program.clone(),
        },
        Platform::MacOs => Installer::Mac {
            // The program lies in `Contents/MacOS` of the app.
            app: here
                .program
                .ancestors()
                .nth(3)
                .ok_or_else(|| Fault::new("The program is in no app"))?
                .to_owned(),
            unpacks_in: cache.folder().join("unpacked"),
        },
        Platform::Linux => Installer::Linux {
            package: match here.package {
                Some(package) => package,
                None => LinuxPackage::read(&read(KIND_FILE)?)
                    .ok_or_else(|| Fault::new("No package manager installed this app"))?,
            },
            title: here.title.clone(),
        },
    };
    Ok(Own {
        updates,
        installer,
        cache,
    })
}

#[cfg(test)]
mod tests;
