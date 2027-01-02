//! The side of the app that runs: which package it was started from, that this version works, and which old ones go.
//!
//! Without a package that can start versions from the home folder there is none of this, and the package manager installs updates.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportLevel,
};
use kangentic_shared_domain::missing_file::is_not_found;
use kangentic_shared_domain::release::compare_versions;
use kangentic_startup::updater::{
    HomeUpdates, InstallRecord as _, InstallRecordFile, Unpacked, UpdateInstallRecord,
    UpdateTrigger, UpdateTriggerWord,
};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::AbortHandle;

use super::base::base_of;
use super::record::{Base, PackageKind, Record, RecordError, unpacked_versions};
use super::unpack::{UnpackError, unpack};
use super::{is_version, version_of};
use crate::fault::Fault;
use crate::install::Programs;

/// An old version is deleted once the app has settled, and the agents that came back have written their hooks again.
const PRUNES_AFTER: Duration = Duration::from_secs(60);

/// What an unpack is called until it is whole.
pub(super) const UNFINISHED: &str = ".staging-";

/// What only the Electron app leaves beside the versions.
const OF_OLD_APP: &str = ".launch-profile";

/// See the module.
pub struct HomeInstall {
    root: PathBuf,
    base: Base,
    /// The version in the home folder that this program is. `None` for the package itself.
    running: Option<String>,
    programs: Arc<dyn Programs>,
    reporter: ChokepointReporter,
    /// One change of the record at a time.
    record: Mutex<()>,
    /// An unpack and a prune take turns, or the prune could delete a folder that is not listed yet.
    folders: Mutex<()>,
    prunes: Mutex<Option<AbortHandle>>,
    /// The versions that this run left to the package manager. The record has them too, but it may be on the disk that failed.
    left: Mutex<BTreeSet<String>>,
}

/// Nothing under these locks can be left half written, so a poisoned one is still good.
fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl HomeInstall {
    /// `program` is this one, and `root` has the versions. `None` where the package manager installs updates.
    #[must_use]
    pub fn find(
        root: PathBuf,
        program: &Path,
        programs: Arc<dyn Programs>,
        reports: Arc<dyn ErrorReports>,
    ) -> Option<Arc<Self>> {
        let running = version_of(program, &root).map(str::to_owned);
        // A version whose package was removed has nothing to update through.
        let base = match &running {
            Some(_) => base_of(Path::new(&Record::read(&root).base?.program)),
            None => base_of(program),
        }?;
        Some(Arc::new(Self {
            root,
            base,
            running,
            programs,
            reporter: ChokepointReporter::new("updater_home_install", reports),
            record: Mutex::default(),
            folders: Mutex::default(),
            prunes: Mutex::default(),
            left: Mutex::default(),
        }))
    }

    /// The first start of a version is its install. Restart to update has already written itself down.
    pub fn note_first_launch(&self, installs: &InstallRecordFile, now_ms: i64) {
        let Some(version) = &self.running else {
            return;
        };
        let state = Record::read(&self.root).state(version);
        if state.is_some_and(|state| state.confirmed) || installs.trigger_for(version).is_some() {
            return;
        }
        installs.patch(&UpdateInstallRecord {
            trigger: Some(UpdateTrigger {
                word: UpdateTriggerWord::Launch,
                version: version.clone(),
                started_at: now_ms.into(),
                installer_pid: None,
            }),
            ..UpdateInstallRecord::default()
        });
    }

    /// The board of this version can be used: the package that started it can end, and may start it again. Old versions go a minute
    /// later.
    pub fn confirm(self: &Arc<Self>, runtime: &Handle) {
        if let Some(version) = &self.running {
            self.change("confirm", |record| record.note_window(version));
        } else if !self.root.exists() {
            return;
        }
        self.prune_later(runtime);
    }

    /// Counted from the last call.
    fn prune_later(self: &Arc<Self>, runtime: &Handle) {
        let this = Arc::clone(self);
        let prunes = runtime.spawn(async move {
            tokio::time::sleep(PRUNES_AFTER).await;
            let prunes = move || match this.prune() {
                Ok(versions) if versions.is_empty() => {}
                Ok(versions) => {
                    let versions = versions.join(", ");
                    tracing::info!(
                        "[UPDATER] Removed old versions from the home folder: {versions}"
                    );
                }
                // The next start tries again.
                Err(error) => {
                    this.warn(
                        "prune",
                        &Fault::of_system("Cannot remove a version", &error),
                    );
                }
            };
            // It fails only when the program ends meanwhile.
            let _ = tokio::task::spawn_blocking(prunes).await;
        });
        if let Some(before) = held(&self.prunes).replace(prunes.abort_handle()) {
            before.abort();
        }
    }

    /// Deletes the versions that nothing needs, and answers which. The record forgets each of them first, so that one that is half
    /// gone is never started.
    fn prune(&self) -> io::Result<Vec<String>> {
        let _turn = held(&self.folders);
        let running = self.programs.running_programs()?;
        let is_used = |version: &str| {
            let mut used = running
                .iter()
                .filter_map(|program| version_of(program, &self.root));
            used.any(|used| used == version)
        };
        let unpacked = unpacked_versions(&self.root);
        let record = self.load().map_err(io::Error::other)?;
        let mut old = record.to_prune(&unpacked, self.running.as_deref());
        old.retain(|version| !is_used(version));
        let current = self.current();
        let is_forgotten = self.change("prune", |record| {
            record.keep_only(|record, version| {
                if unpacked.contains(version) && !old.contains(version) {
                    return true;
                }
                // A newer one that cannot run here keeps its entry, or its update would be tried again.
                record.cannot_run(version) && compare_versions(version, current).is_gt()
            });
        });
        if !is_forgotten {
            return Ok(Vec::new());
        }
        for version in &old {
            fs::remove_dir_all(self.root.join(version))?;
        }
        remove_unfinished(&self.root)?;
        if !self.root.join(OF_OLD_APP).is_symlink() && self.root.join(OF_OLD_APP).is_dir() {
            fs::remove_dir_all(self.root.join(OF_OLD_APP))?;
        }
        Ok(old.into_iter().collect())
    }

    /// The record, without the versions of a package that was replaced since.
    fn load(&self) -> Result<Record, RecordError> {
        let mut record = Record::load(&self.root)?;
        if self.running.is_none() && !record.is_of(&self.base) {
            record.forget_versions(self.base.clone());
        }
        Ok(record)
    }

    /// [`load`](Self::load) for somebody who only asks. Nothing is installed then that the record could not name.
    fn seen(&self) -> Record {
        self.load().unwrap_or_default()
    }

    /// The version that an update is compared with.
    fn current(&self) -> &str {
        self.running.as_deref().unwrap_or(&self.base.version)
    }

    fn is_left(&self, record: &Record, version: &str) -> bool {
        held(&self.left).contains(version) || record.cannot_run(version)
    }

    /// Unpacks a deb and lists the version, which the package may start from then on.
    fn put(
        self: &Arc<Self>,
        version: &str,
        deb: &Path,
        runtime: &Handle,
    ) -> Result<Unpacked, UnpackError> {
        let _turn = held(&self.folders);
        let unpacked = unpack(&*self.programs, &self.root, version, deb, &self.base)?;
        if unpacked == Unpacked::Ready {
            // A folder that is not listed is never started, so this is a part of the install.
            self.try_change(|record| record.list(version))
                .map_err(UnpackError::Unlisted)?;
            // The release that this one replaces may never have run, and nothing else would delete it.
            self.prune_later(runtime);
        }
        Ok(unpacked)
    }

    /// Changes the record on the disk. A failure leaves the old one, and is reported. This run goes on as before.
    fn change(&self, stage: &str, change: impl FnOnce(&mut Record)) -> bool {
        match self.try_change(change) {
            Ok(()) => true,
            Err(error) => {
                self.warn(stage, &error);
                false
            }
        }
    }

    fn try_change(&self, change: impl FnOnce(&mut Record)) -> Result<(), Fault> {
        let _turn = held(&self.record);
        let mut record = self.load().map_err(|error| match error {
            RecordError::Torn => Fault::new(error.to_string()),
            RecordError::Unreadable(error) => {
                Fault::of_system("Cannot read the record of the versions", &error)
            }
        })?;
        change(&mut record);
        record
            .save(&self.root)
            .map_err(|error| Fault::of_system("Cannot save the record of the versions", &error))
    }

    fn warn(&self, stage: &str, fault: &Fault) {
        tracing::warn!("[UPDATER] {stage}: {fault}");
        let caught: Caught = fault.caught();
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), stage.to_owned())].into(),
            level: ReportLevel::Warning,
            ..ChokepointDetails::default()
        };
        self.reporter.report(&caught, details);
    }
}

/// The versions, as the updater asks for them. It lives on a thread that may not wait.
pub struct HomeOfUpdater {
    pub home: Arc<HomeInstall>,
    /// Runs the unpack.
    pub runtime: Handle,
}

impl HomeUpdates for HomeOfUpdater {
    fn note_auto_update(&self, is_enabled: bool) {
        // Without the member they are on.
        if self.home.seen().auto_update.unwrap_or(true) != is_enabled {
            self.home.change("save_auto_update", |record| {
                record.auto_update = Some(is_enabled);
            });
        }
    }

    fn package_folder(&self) -> String {
        let folder = Path::new(&self.home.base.program).parent();
        folder.map_or_else(String::new, |folder| folder.to_string_lossy().into_owned())
    }

    fn is_rpm(&self) -> bool {
        self.home.base.kind == PackageKind::Rpm
    }

    fn can_install(&self, version: &str) -> bool {
        is_version(version) && !self.home.is_left(&self.home.seen(), version)
    }

    fn has_version_for_package_manager(&self) -> bool {
        let (home, record) = (&self.home, self.home.seen());
        let is_newer = |version: &str| compare_versions(version, home.current()).is_gt();
        let mut of_record = record.listed().filter(|version| record.cannot_run(version));
        of_record.any(is_newer) || held(&home.left).iter().any(|version| is_newer(version))
    }

    fn is_installed(&self, version: &str) -> bool {
        let record = self.home.seen();
        !self.home.is_left(&record, version)
            && record.state(version).is_some()
            && unpacked_versions(&self.home.root).contains(version)
    }

    fn install(
        &self,
        version: &str,
        deb: &str,
    ) -> LocalBoxFuture<'static, Result<Unpacked, Caught>> {
        let (home, runtime) = (Arc::clone(&self.home), self.runtime.clone());
        let (version, deb) = (version.to_owned(), PathBuf::from(deb));
        let (tells, unpacked) = oneshot::channel();
        // Not one of the runtime's threads. The app waits for those as it ends, and the one that is opened meanwhile unpacks into the
        // same folder, which this one would then remove.
        let unpacking = thread::Builder::new().name("unpack".to_owned());
        let unpacking = unpacking.spawn(move || {
            // Nobody asks any more when the app ends.
            let _ = tells.send(home.put(&version, &deb, &runtime));
        });
        Box::pin(async move {
            unpacking.map_err(|error| UnpackError::io("Cannot start an unpack")(error).caught())?;
            match unpacked.await {
                Ok(unpacked) => unpacked.map_err(|error| error.caught()),
                // It stopped in the middle.
                Err(_) => Err(UnpackError::CutOff("The unpack".to_owned()).caught()),
            }
        })
    }

    fn leave_to_package_manager(&self, version: &str) {
        held(&self.home.left).insert(version.to_owned());
        self.home.change("needs_package", |record| {
            record.change(version, |state| state.needs_package = true);
        });
    }

    fn select(&self, version: &str) {
        self.home.change("select", |record| {
            record.selected = Some(version.to_owned())
        });
    }
}

/// One unpack runs at a time, so all that has such a name was cut off.
pub(super) fn remove_unfinished(root: &Path) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(UNFINISHED) {
            remove_whatever(&entry.path())?;
        }
    }
    Ok(())
}

/// Removes a folder with all in it, a file, or a link without what it leads to. Nothing there is fine too.
pub(super) fn remove_whatever(place: &Path) -> io::Result<()> {
    let removed = match fs::symlink_metadata(place) {
        Ok(about) if about.is_dir() => fs::remove_dir_all(place),
        Ok(_) => fs::remove_file(place),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if !is_not_found(&error) => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
