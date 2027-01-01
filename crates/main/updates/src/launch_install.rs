//! Windows: installs an update that is on the disk already, as somebody opens the app (`updater-launch-install.ts` of the desktop
//! app after 0.74.0). With no window, session or database yet there is nothing to interrupt, and the installer opens the new version.
//!
//! It may never keep the app from opening. Each version is tried once, that try is on the disk before the installer starts, and the
//! look at the feed has a limit. A start with nothing to install reads one small file. Nothing is downloaded here.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kangentic_shared_domain::release::compare_versions;
use kangentic_startup::updater::{
    InstallRecord as _, InstallRecordFile, UpdateInstallRecord, UpdateTrigger, UpdateTriggerWord,
};

use crate::choice::is_update;
use crate::download::{Cache, Waiting};
use crate::engine::{Here, Own, mark, read_own};
use crate::fault::Fault;
use crate::feed::feed_name;
use crate::install::{Installer, Prepared, Programs};
use crate::look::latest;
use crate::net::{Net, SystemNet};
use crate::news::ThisProgram;
use crate::system::InstallPrograms;

/// For the feed, the hash and the signature together. After it the app opens.
const LOOKS_FOR: Duration = Duration::from_secs(4);

/// How long after an install began a start still allows for its installer. One that hangs may not keep the app from opening.
const INSTALLER_RUNS_FOR: Duration = Duration::from_secs(2 * 60);

/// An empty file beside the installer that asks it to open the new version at its end. The installer of a quit opens nothing by
/// itself, and ends each copy of the app it finds. `one-click.nsh` reads this name, and so do the installers of the desktop app.
const REOPEN_NOTE: &str = "reopen-after-update";

/// What a start of the app does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    Opens,
    /// An installer needs the app's files, and opens the new version.
    Ends,
}

/// Installs the update that waits, when there is one. `is_used` says whether a part of the app still runs, such as the core with its
/// agents after the window was closed. It is asked only when there is something to install, and then nothing is.
pub async fn install_at_launch(
    program: &ThisProgram,
    record: &InstallRecordFile,
    is_automatic: bool,
    is_used: impl Future<Output = bool>,
) -> Launch {
    let known = record.read();
    if !names_a_newer_version(&known, env!("CARGO_PKG_VERSION")) {
        return Launch::Opens;
    }
    let launching = Launching {
        here: program.here(),
        net: Arc::new(SystemNet),
        programs: Arc::new(InstallPrograms),
        record,
    };
    launching.run(known, is_automatic, is_used).await
}

fn is_newer(version: &str, here: &str) -> bool {
    compare_versions(version, here).is_gt()
}

fn names_a_newer_version(known: &UpdateInstallRecord, here: &str) -> bool {
    let installed = known.trigger.as_ref().map(|trigger| &trigger.version);
    let named = [known.downloaded_version.as_ref(), installed];
    named.into_iter().flatten().any(|it| is_newer(it, here))
}

struct Launching<'a> {
    here: Here,
    net: Arc<dyn Net>,
    programs: Arc<dyn Programs>,
    record: &'a InstallRecordFile,
}

/// Ends the read of the package once nobody waits for it, so that it does not slow the app as it opens.
struct StopsReading(Arc<AtomicBool>);

impl Drop for StopsReading {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Launching<'_> {
    async fn run(
        &self,
        known: UpdateInstallRecord,
        is_automatic: bool,
        is_used: impl Future<Output = bool>,
    ) -> Launch {
        // A package without a place for its updates installs none.
        let own = read_own(&self.here).ok();
        let is_newer = |version: &str| is_newer(version, &self.here.version);
        if let Some(trigger) = known.trigger.filter(|it| is_newer(&it.version)) {
            let cache = own.as_ref().map(|own| &own.cache);
            if let Some(answer) = self.during_an_earlier_one(&trigger, cache) {
                return answer;
            }
        }
        let version = known.downloaded_version.filter(|it| is_newer(it));
        let (Some(version), Some(own), true) = (version, own, is_automatic) else {
            return Launch::Opens;
        };
        let was_tried = known.tried_at_launch.as_ref() == Some(&version);
        let waiting = if was_tried { None } else { own.cache.waiting() };
        let Some(waiting) = waiting else {
            return Launch::Opens;
        };
        if is_used.await {
            tracing::info!("[UPDATER] The app still runs, so its update is not installed now");
            return Launch::Opens;
        }
        let looking = self.look_at(&own, waiting, &version);
        let prepared = match tokio::time::timeout(LOOKS_FOR, looking).await {
            Ok(Ok(Some(prepared))) => prepared,
            Ok(Ok(None)) => return Launch::Opens,
            // Most often there is no network. The check some seconds later sees the same and says what is broken.
            Ok(Err(fault)) => {
                tracing::info!("[UPDATER] No install at this start: {fault}");
                return Launch::Opens;
            }
            Err(_) => {
                tracing::info!("[UPDATER] No install at this start: the look took too long");
                return Launch::Opens;
            }
        };
        self.install(&own.installer, &prepared, version)
    }

    /// What an install of a newer version that has begun before means for this start. None when it is over.
    fn during_an_earlier_one(
        &self,
        trigger: &UpdateTrigger,
        cache: Option<&Cache>,
    ) -> Option<Launch> {
        let started = trigger.started_at.as_f64().unwrap_or_default();
        let is_recent = now() - started < INSTALLER_RUNS_FOR.as_secs_f64() * 1000.0;
        if trigger.word == UpdateTriggerWord::Launch {
            // Its window is on the screen, and it opens the new version.
            let process = trigger.installer_pid.filter(|_| is_recent)?;
            return self.programs.is_running(process).then_some(Launch::Ends);
        }
        if let Some(Waiting { file, .. }) = cache.and_then(Cache::waiting) {
            let note = file.with_file_name(REOPEN_NOTE);
            if self.programs.is_held(&file) {
                // A second installer would end itself at once, with no app open and the one try spent.
                if !is_recent {
                    return Some(Launch::Opens);
                }
                // Nobody sees this one, and it ends each copy of the app. After a restart it opens the new version by itself.
                let is_asked = trigger.word != UpdateTriggerWord::Quit || leave(&note);
                return Some(if is_asked {
                    Launch::Ends
                } else {
                    Launch::Opens
                });
            }
            // There is none most often. One that stays opens the app once after some later quit.
            let _ = std::fs::remove_file(note);
        }
        // So soon the first installer may only be starting.
        is_recent.then_some(Launch::Opens)
    }

    /// The package, when the feed still offers exactly this one, and it is whole and of our signer.
    async fn look_at(
        &self,
        own: &Own,
        waiting: Waiting,
        version: &str,
    ) -> Result<Option<Prepared>, Fault> {
        let stop = Arc::new(AtomicBool::new(false));
        let stops = StopsReading(Arc::clone(&stop));
        let sha512 = waiting.sha512.clone();
        // It is read while the feed answers, because both have to fit into the limit.
        let reading = tokio::task::spawn_blocking(move || waiting.checked(&stop));
        let feed = feed_name(self.here.system, self.here.processor);
        let found = latest(&*self.net, &own.updates.place, feed, &mark(0)).await?;
        let release = &found.release;
        let needs = release.minimum_system_version.as_deref();
        let is_offered = release.version == version
            && is_update(&self.here.version, version, needs, &self.here.kernel)?
            && release
                .files()?
                .iter()
                .any(|file| file.sha512.as_ref() == Some(&sha512));
        if !is_offered {
            return Ok(None);
        }
        let Ok(Some(file)) = reading.await else {
            return Ok(None);
        };
        drop(stops);
        let (installer, programs) = (own.installer.clone(), Arc::clone(&self.programs));
        let preparing = tokio::task::spawn_blocking(move || installer.prepare(&*programs, &file));
        let prepared = preparing.await;
        prepared
            .unwrap_or_else(|_| Err(Fault::new("The look at the signature stopped")))
            .map(Some)
    }

    fn install(&self, installer: &Installer, prepared: &Prepared, version: String) -> Launch {
        let mut trigger = UpdateTrigger {
            word: UpdateTriggerWord::Launch,
            version: version.clone(),
            started_at: millis().into(),
            installer_pid: None,
        };
        let is_saved = self.record.patch(&UpdateInstallRecord {
            tried_at_launch: Some(version),
            trigger: Some(trigger.clone()),
            ..UpdateInstallRecord::default()
        });
        // A try that is not on the disk could come again at each start.
        if !is_saved {
            return Launch::Opens;
        }
        match installer.install_in_sight(&*self.programs, prepared) {
            Ok(process) => {
                trigger.installer_pid = Some(process);
                // Without it a start during the install opens the old version, and the installer ends that.
                let _ = self.record.patch(&UpdateInstallRecord {
                    trigger: Some(trigger),
                    ..UpdateInstallRecord::default()
                });
                Launch::Ends
            }
            Err(fault) => {
                // The app opens as it always does, and its end or Restart to update still installs this version.
                tracing::warn!("[UPDATER] No install at this start: {fault}");
                Launch::Opens
            }
        }
    }
}

/// False when the installer was not asked. The app opens then, the installer ends it, and the user opens the new version by hand.
fn leave(note: &Path) -> bool {
    std::fs::write(note, "").is_ok()
}

fn millis() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    u64::try_from(since.unwrap_or_default().as_millis()).unwrap_or(u64::MAX)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a time in milliseconds is whole in this for 200,000 years"
)]
fn now() -> f64 {
    millis() as f64
}

#[cfg(test)]
mod tests;
