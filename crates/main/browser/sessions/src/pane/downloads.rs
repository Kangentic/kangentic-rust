//! What becomes of a file a page downloads: it goes to the user's Downloads folder under a free name, its
//! window's taskbar shows how far it is, and the window hears how it ended.
//!
//! No box ever asks where to save, because one would stop a page an agent is driving. Refusing would protect
//! nothing, since the agent can write files anyway.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kangentic_shared_types::{BrowserDownloadDone, BrowserDownloadDoneState};

/// Above 1 the taskbar shows a bar with no end, for a server that does not say how large the file is.
pub const INDETERMINATE_PROGRESS: f64 = 2.0;
const NO_PROGRESS: f64 = -1.0;

/// The app's window around the page that began the download.
pub trait DownloadWindow: Send + Sync {
    fn is_destroyed(&self) -> bool;
    /// On the taskbar: up to 1 how much is there, [`INDETERMINATE_PROGRESS`], or below 0 for no bar.
    fn set_progress_bar(&self, progress: f64);
    /// Sends `BROWSER_DOWNLOAD_DONE` to its screen.
    fn download_done(&self, done: BrowserDownloadDone);
}

pub trait DownloadDisk: Send + Sync {
    /// The user's Downloads folder. A Linux system can have none.
    fn downloads_folder(&self) -> Option<PathBuf>;
    fn exists(&self, path: &Path) -> bool;
}

/// The last part of a path, as Node reads it.
fn base_name(path: &str, is_windows: bool) -> &str {
    let is_separator = |character| character == '/' || (is_windows && character == '\\');
    let has_drive =
        is_windows && matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    let path = if has_drive { &path[2..] } else { path };
    let path = path.trim_end_matches(is_separator);
    path.rsplit(is_separator).next().unwrap_or_default()
}

/// The first free name for a file, with ` (1)`, ` (2)` and so on ahead of its extension. The server names the
/// file, so only the last part of what it said counts.
fn free_name(file_name: &str, is_windows: bool, is_taken: impl Fn(&str) -> bool) -> String {
    let name = base_name(file_name, is_windows);
    let (stem, extension) = match name.rfind('.') {
        Some(at) if at > 0 && name != ".." => name.split_at(at),
        _ => (name, ""),
    };
    let mut candidate = name.to_owned();
    let mut suffix = 0_u64;
    while is_taken(&candidate) {
        suffix += 1;
        candidate = format!("{stem} ({suffix}){extension}");
    }
    candidate
}

/// Where a file with this name goes in a folder.
pub fn unique_download_path(
    folder: &Path,
    file_name: &str,
    exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    folder.join(free_name(file_name, cfg!(windows), |name| {
        exists(&folder.join(name))
    }))
}

/// A download that runs. It keeps the window it began in, also when its page moves to another one.
#[derive(Clone)]
pub struct Download {
    path: PathBuf,
    window: Option<Arc<dyn DownloadWindow>>,
}

impl Download {
    /// `None` when there is no Downloads folder. The original then lets the browser ask the user where. A pane
    /// cannot ask, so there the download is refused.
    #[must_use]
    pub fn begin(
        file_name: &str,
        window: Option<Arc<dyn DownloadWindow>>,
        disk: &dyn DownloadDisk,
    ) -> Option<Self> {
        let Some(folder) = disk.downloads_folder() else {
            tracing::warn!(
                "[BROWSER_DOWNLOAD] no downloads folder; leaving the save path to Chromium"
            );
            return None;
        };
        let path = unique_download_path(&folder, file_name, |path| disk.exists(path));
        tracing::info!("[BROWSER_DOWNLOAD] {file_name} -> {}", path.display());
        Some(Self { path, window })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn live_window(&self) -> Option<&Arc<dyn DownloadWindow>> {
        self.window.as_ref().filter(|window| !window.is_destroyed())
    }

    pub fn progress(&self, received: u64, total: Option<u64>) {
        #[expect(clippy::cast_precision_loss, reason = "a share of a bar")]
        let share = total
            .filter(|total| *total > 0)
            .map_or(INDETERMINATE_PROGRESS, |total| {
                received as f64 / total as f64
            });
        if let Some(window) = self.live_window() {
            window.set_progress_bar(share);
        }
    }

    pub fn finish(self, state: BrowserDownloadDoneState) {
        let file_name = self
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        tracing::info!(
            "[BROWSER_DOWNLOAD] {file_name} finished: {}",
            state.as_str()
        );
        if let Some(window) = self.live_window() {
            window.set_progress_bar(NO_PROGRESS);
            window.download_done(BrowserDownloadDone {
                file_name,
                file_path: self.path.to_string_lossy().into_owned(),
                state,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_gets_the_name_the_original_gives_it() {
        for (recording, is_windows) in [
            ("download-name-windows", true),
            ("download-name-posix", false),
        ] {
            for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), recording) {
                let name: String = case.argument(0);
                let taken: Vec<String> = case.argument(1);
                case.assert_returns(&free_name(&name, is_windows, |name| {
                    taken.iter().any(|taken| taken == name)
                }));
            }
        }
    }
}
