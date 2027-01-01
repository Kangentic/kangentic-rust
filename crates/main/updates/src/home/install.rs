//! The side of the app that runs: which package it was started from, that this version works, and which old ones go.
//!
//! Without a package that can start versions from the home folder there is none of this, and the package manager installs updates.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportLevel,
};
use kangentic_shared_domain::release::compare_versions;
use kangentic_startup::updater::{
    InstallRecord as _, InstallRecordFile, UpdateInstallRecord, UpdateTrigger, UpdateTriggerWord,
};
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use super::base::base_of;
use super::record::{Base, Record, RecordError, unpacked_versions};
use super::version_of;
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
                Ok(versions) => tracing::info!(
                    "[UPDATER] Removed old versions from the home folder: {}",
                    versions.join(", ")
                ),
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
        let current = self.running.as_deref().unwrap_or(&self.base.version);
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

/// One unpack runs at a time, so every such folder is one that was cut off.
pub(super) fn remove_unfinished(root: &Path) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with(UNFINISHED) && entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
