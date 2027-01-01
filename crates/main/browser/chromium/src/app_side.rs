//! The app's side of the panes. Nothing in here links Chromium.

#[cfg(windows)]
mod ahead;
mod deleted;
mod desk;
mod devtools;
#[cfg(windows)]
mod graphics;
mod pane;
#[cfg(not(all(target_os = "macos", feature = "engine")))]
mod process;
mod processes;
mod window;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kangentic_browser_pane::{
    Pane, PaneError, PaneProcess, PaneSetup, PaneSystem, ProfileName, Reply, SavedProfile,
    WindowThread, reply,
};
use kangentic_shared_domain::missing_file::{is_not_found, remove_tree};

use desk::{First, Line};
#[cfg(all(target_os = "macos", feature = "engine"))]
pub(crate) use desk::{Helper, Launcher, Said};
#[cfg(all(target_os = "macos", feature = "engine"))]
pub(crate) use window::{Host, HostWindows, parts_around};

use crate::{CHROMIUM, OwnPage, plain_path};

/// How long a browser that ended may still hold its files.
const FILES_LIMIT: Duration = Duration::from_secs(10);

/// Browser panes drawn by the ready-made Chromium.
pub(crate) struct ChromiumPanes {
    line: Arc<Line>,
    data_dir: PathBuf,
}

impl ChromiumPanes {
    /// `helper` is the program that holds Chromium. Nothing starts until the first pane.
    #[cfg(not(all(target_os = "macos", feature = "engine")))]
    pub(crate) fn new(
        thread: Arc<dyn WindowThread>,
        data_dir: PathBuf,
        helper: PathBuf,
        without_graphics_card: bool,
    ) -> Self {
        let data_dir = plain_path(&data_dir);
        let launcher = Box::new(process::Program {
            path: helper,
            without_graphics_card,
        });
        let line = desk::start(thread, window::system(), launcher, data_dir.clone());
        Self { line, data_dir }
    }

    /// Chromium runs in the app itself, so there is no helper. Nothing of it loads until the first pane.
    #[cfg(all(target_os = "macos", feature = "engine"))]
    pub(crate) fn new(
        thread: Arc<dyn WindowThread>,
        data_dir: PathBuf,
        _helper: PathBuf,
        without_graphics_card: bool,
    ) -> Self {
        let data_dir = plain_path(&data_dir);
        let (thread, launcher) =
            crate::in_app::mac::engine::open(thread, data_dir.clone(), without_graphics_card);
        let line = desk::start(
            thread,
            window::system(),
            Box::new(launcher),
            data_dir.clone(),
        );
        Self { line, data_dir }
    }
}

impl ChromiumPanes {
    pub(crate) fn keep_warm(&self) {
        self.line.post(desk::Desk::keep_warm);
    }

    pub(crate) fn open_own(
        &self,
        profile: &ProfileName,
        setup: PaneSetup,
        page: OwnPage,
    ) -> Reply<Arc<dyn Pane>> {
        let (to, answer) = reply();
        let profile = profile.clone();
        self.line
            .post(move |desk| desk.create(profile, setup, First::Own(page), to));
        answer
    }
}

fn as_pane_error(error: &io::Error) -> PaneError {
    PaneError::System {
        code: error.raw_os_error().unwrap_or_default(),
        message: error.to_string(),
    }
}

/// Remove a folder, waiting for a browser that has just ended to let go of it. One that is not there is
/// not an error.
fn remove_folder(folder: &Path) -> Result<(), PaneError> {
    remove_within(folder, FILES_LIMIT)
}

fn remove_within(folder: &Path, limit: Duration) -> Result<(), PaneError> {
    let end = Instant::now() + limit;
    loop {
        match remove_tree(folder) {
            Ok(()) => return Ok(()),
            Err(error) if Instant::now() > end => {
                return Err(as_pane_error(&error));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

impl PaneSystem for ChromiumPanes {
    fn is_available(&self) -> bool {
        true
    }

    fn browser_version(&self) -> Option<String> {
        Some(CHROMIUM.map(|part| part.to_string()).join("."))
    }

    fn create(&self, profile: &ProfileName, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        let (to, answer) = reply();
        let profile = profile.clone();
        self.line
            .post(move |desk| desk.create(profile, setup, First::Nothing, to));
        answer
    }

    fn saved_profiles(&self) -> Result<Vec<SavedProfile>, PaneError> {
        let unreadable = |error: io::Error| PaneError::ProfilesUnreadable {
            message: error.to_string(),
        };
        let folders = match self.data_dir.read_dir() {
            Ok(folders) => folders,
            // Windows says of a file in the folder's place that nothing is there.
            Err(error) if is_not_found(&error) && !self.data_dir.is_file() => return Ok(Vec::new()),
            Err(error) => return Err(unreadable(error)),
        };
        let is_deleted = deleted::is_noted(&self.data_dir).map_err(unreadable)?;
        let mut profiles = Vec::new();
        for folder in folders {
            let folder = folder.map_err(unreadable)?;
            let Some(name) = folder
                .file_name()
                .to_str()
                .and_then(ProfileName::from_folder)
            else {
                continue;
            };
            if is_deleted(&name) {
                continue;
            }
            let modified = folder.metadata().and_then(|folder| folder.modified()).ok();
            profiles.push(SavedProfile { name, modified });
        }
        Ok(profiles)
    }

    fn clear_profile(&self, profile: &ProfileName) -> Reply<()> {
        let (to, answer) = reply();
        let profile = profile.clone();
        self.line.post(move |desk| desk.clear_profile(profile, to));
        answer
    }

    fn delete_profile(&self, profile: &ProfileName) -> Reply<()> {
        let (to, answer) = reply();
        let profile = profile.clone();
        self.line.post(move |desk| desk.delete_profile(profile, to));
        answer
    }

    fn processes(&self) -> Reply<Vec<PaneProcess>> {
        let (to, answer) = reply();
        self.line.post(move |desk| {
            let Some(helper) = desk.process() else {
                return to.send(Ok(Vec::new()));
            };
            // Off the desk's thread, because reading every process takes a few milliseconds.
            std::thread::spawn(move || to.send(Ok(processes::of_browser(helper))));
        });
        answer
    }

    fn shut_down(&self) -> Reply<()> {
        let (to, answer) = reply();
        self.line.post(move |desk| desk.shut_down(to));
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profiles_folder_reads_back() {
        let profile = ProfileName::from_jar("kng-one").unwrap();
        assert_eq!(ProfileName::from_folder(&profile.folder()), Some(profile));
    }

    #[test]
    fn the_saved_profiles_are_the_folders_with_the_name_of_one() {
        let data = tempfile::tempdir().unwrap();
        let panes_in = |data_dir: PathBuf| ChromiumPanes {
            line: desk::ended_line(),
            data_dir,
        };
        let panes = panes_in(data.path().to_owned());
        assert!(panes.is_available());
        assert_eq!(panes.saved_profiles(), Ok(Vec::new()));
        let profile = ProfileName::from_jar("kng-one").unwrap();
        for folder in [profile.folder(), "Cache".to_owned()] {
            std::fs::create_dir(data.path().join(folder)).unwrap();
        }
        let saved = panes.saved_profiles().unwrap();
        assert_eq!(saved.len(), 1, "{saved:?}");
        assert!(saved[0].name == profile && saved[0].modified.is_some());
        // Its browser runs still, and the folder goes at the next start.
        deleted::note(data.path(), &profile).unwrap();
        assert_eq!(panes.saved_profiles(), Ok(Vec::new()));

        // No browser ran yet, and so there is no folder.
        assert_eq!(
            panes_in(data.path().join("gone")).saved_profiles(),
            Ok(Vec::new())
        );
        let file = data.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert!(matches!(
            panes_in(file).saved_profiles(),
            Err(PaneError::ProfilesUnreadable { .. })
        ));
    }

    /// The browser holds its files for a moment longer than it runs.
    #[cfg(windows)]
    #[test]
    fn a_folder_goes_once_its_files_are_let_go() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let folder = tempfile::tempdir().unwrap();
        let profile = folder.path().join("one");
        std::fs::create_dir(&profile).unwrap();
        let mut alone = std::fs::File::options();
        alone.write(true).create_new(true).share_mode(0);
        let held = alone.open(profile.join("Cookies")).unwrap();
        assert!(matches!(
            remove_within(&profile, Duration::ZERO),
            Err(PaneError::System { .. })
        ));
        let ends = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(held);
        });
        assert_eq!(remove_folder(&profile), Ok(()));
        assert!(!profile.exists());
        ends.join().unwrap();
    }

    #[test]
    fn removing_a_profile_folder_leaves_the_others() {
        let profiles = tempfile::tempdir().unwrap();
        let (gone, kept) = (profiles.path().join("gone"), profiles.path().join("kept"));
        std::fs::create_dir_all(gone.join("Network")).unwrap();
        std::fs::create_dir(&kept).unwrap();
        assert_eq!(remove_folder(&gone), Ok(()));
        assert_eq!(remove_folder(&gone), Ok(()));
        assert!(!gone.exists() && kept.exists());
    }
}
