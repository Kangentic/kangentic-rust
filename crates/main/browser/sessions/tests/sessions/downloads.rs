//! Downloads and permissions: the cases of `webview-download-policy.test.ts`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kangentic_browser_pane::PermissionKind;
use kangentic_browser_sessions::pane::downloads::{DownloadDisk, DownloadWindow};
use kangentic_browser_sessions::pane::guest_policy::GuestPolicy;
use kangentic_shared_types::{BrowserDownloadDone, BrowserDownloadDoneState};

pub struct FakeDisk {
    pub folder: Option<PathBuf>,
    pub taken: Vec<PathBuf>,
}

impl DownloadDisk for FakeDisk {
    fn downloads_folder(&self) -> Option<PathBuf> {
        self.folder.clone()
    }
    fn exists(&self, path: &Path) -> bool {
        self.taken.iter().any(|taken| taken == path)
    }
}

/// What its taskbar showed, and what its screen heard.
#[derive(Default)]
pub struct FakeDownloadWindow {
    pub bars: Mutex<Vec<f64>>,
    pub done: Mutex<Vec<BrowserDownloadDone>>,
    pub is_destroyed: Mutex<bool>,
}

impl DownloadWindow for FakeDownloadWindow {
    fn is_destroyed(&self) -> bool {
        *self.is_destroyed.lock().unwrap()
    }
    fn set_progress_bar(&self, progress: f64) {
        self.bars.lock().unwrap().push(progress);
    }
    fn download_done(&self, done: BrowserDownloadDone) {
        self.done.lock().unwrap().push(done);
    }
}

pub fn policy(folder: Option<&Path>, taken: &[&str]) -> GuestPolicy {
    GuestPolicy {
        is_permission_allowed: Box::new(|word| word == "clipboard-sanitized-write"),
        disk: Arc::new(FakeDisk {
            folder: folder.map(Path::to_owned),
            taken: taken
                .iter()
                .filter_map(|name| Some(folder?.join(name)))
                .collect(),
        }),
    }
}

fn downloads() -> PathBuf {
    std::env::temp_dir().join("downloads")
}

#[test]
fn a_download_shows_how_far_it_is_and_says_how_it_ended() {
    let (folder, window) = (downloads(), Arc::new(FakeDownloadWindow::default()));
    let policy = policy(Some(&folder), &["report.pdf"]);
    let download = policy.download("report.pdf", Some(window.clone())).unwrap();
    let path = folder.join("report (1).pdf");
    assert_eq!(download.path(), path);
    download.progress(50, Some(100));
    download.progress(50, None);
    download.progress(50, Some(0));
    assert!(window.done.lock().unwrap().is_empty());
    download.finish(BrowserDownloadDoneState::Interrupted);
    assert_eq!(*window.bars.lock().unwrap(), [0.5, 2.0, 2.0, -1.0]);
    assert_eq!(
        *window.done.lock().unwrap(),
        [BrowserDownloadDone {
            file_name: "report (1).pdf".to_owned(),
            file_path: path.to_string_lossy().into_owned(),
            state: BrowserDownloadDoneState::Interrupted,
        }]
    );
}

#[test]
fn a_file_is_saved_with_no_window_to_tell() {
    let folder = downloads();
    let policy = policy(Some(&folder), &[]);
    let download = policy.download("a.txt", None).unwrap();
    assert_eq!(download.path(), folder.join("a.txt"));
    download.progress(1, Some(2));
    download.finish(BrowserDownloadDoneState::Completed);

    let window = Arc::new(FakeDownloadWindow::default());
    let download = policy.download("a.txt", Some(window.clone())).unwrap();
    *window.is_destroyed.lock().unwrap() = true;
    download.progress(1, Some(2));
    download.finish(BrowserDownloadDoneState::Completed);
    assert!(window.bars.lock().unwrap().is_empty() && window.done.lock().unwrap().is_empty());
}

#[test]
fn a_computer_without_a_downloads_folder_saves_nothing() {
    assert!(policy(None, &[]).download("a.txt", None).is_none());
}

#[test]
fn a_page_may_do_what_electron_lets_it_do() {
    let policy = policy(None, &[]);
    for refused in [
        PermissionKind::Microphone,
        PermissionKind::Camera,
        PermissionKind::Geolocation,
        PermissionKind::Notifications,
        PermissionKind::OtherSensors,
        PermissionKind::ClipboardRead,
        PermissionKind::FileAccess,
        PermissionKind::LocalFonts,
        PermissionKind::Midi,
        PermissionKind::WindowManagement,
        PermissionKind::CertificateBox,
        PermissionKind::Unknown,
    ] {
        assert!(!policy.allows(refused), "{refused:?}");
    }
    // Electron does not ask about these two.
    assert!(policy.allows(PermissionKind::Autoplay));
    assert!(policy.allows(PermissionKind::MultipleDownloads));
}
