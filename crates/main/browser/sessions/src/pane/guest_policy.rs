//! What every browser page gets before its first load: what it may ask the user's computer for, and where its
//! downloads go. The script that runs ahead of the page's own is in `guest_page_script`.
//!
//! The original sets this on a cookie jar's session, once for each. Here a page asks the app itself, so each
//! page gets it when it is made.

use std::sync::Arc;

use kangentic_browser_pane::PermissionKind;

use crate::pane::downloads::{Download, DownloadDisk, DownloadWindow};

/// `isEmbeddedBrowserPermissionAllowed`, asked with Electron's word for the permission.
pub type PermissionRule = Box<dyn Fn(&str) -> bool + Send + Sync>;

pub struct GuestPolicy {
    pub is_permission_allowed: PermissionRule,
    pub disk: Arc<dyn DownloadDisk>,
}

/// Electron's word for a permission. `None` for one that Electron never asks the app about and grants.
const fn electron_word(kind: PermissionKind) -> Option<&'static str> {
    Some(match kind {
        PermissionKind::Microphone | PermissionKind::Camera => "media",
        PermissionKind::Geolocation => "geolocation",
        PermissionKind::Notifications => "notifications",
        PermissionKind::OtherSensors => "sensors",
        PermissionKind::ClipboardRead => "clipboard-read",
        PermissionKind::FileAccess => "fileSystem",
        PermissionKind::LocalFonts => "local-fonts",
        PermissionKind::Midi => "midi",
        PermissionKind::WindowManagement => "window-management",
        PermissionKind::Unknown => "unknown",
        PermissionKind::MultipleDownloads
        | PermissionKind::Autoplay
        | PermissionKind::CertificateBox => return None,
    })
}

impl GuestPolicy {
    /// Not for [`PermissionKind::CertificateBox`], which depends on who sees the page. It is always a no here.
    #[must_use]
    pub fn allows(&self, kind: PermissionKind) -> bool {
        kind != PermissionKind::CertificateBox
            && electron_word(kind).is_none_or(|word| (self.is_permission_allowed)(word))
    }

    /// `None` refuses the download.
    #[must_use]
    pub fn download(
        &self,
        file_name: &str,
        window: Option<Arc<dyn DownloadWindow>>,
    ) -> Option<Download> {
        Download::begin(file_name, window, &*self.disk)
    }
}
