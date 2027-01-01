//! Updates, release notes and announcements.

use serde::{Deserialize, Serialize};

use crate::json::required;
use crate::text_enum::string_enum;
use crate::{Is, Number, OrUnknown};

string_enum! {
    /// Where the updater stands, as the Updates page and the rail's Update item draw it.
    pub enum UpdatePhase {
        Idle = "idle",
        Checking = "checking",
        Downloading = "downloading",
        Ready = "ready",
        Waiting = "waiting",
        UpToDate = "up-to-date",
        Blocked = "blocked",
    }
}

/// Why an install cannot update itself, and the one thing the user can do about it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateBlockedInfo {
    /// Main's message, translated, shown as written.
    pub message: String,
    /// A terminal command that installs the package already downloaded (Linux with no graphical
    /// password prompt).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_command: Option<String>,
    /// The release page to download from by hand, when no command applies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub phase: UpdatePhase,
    /// The install asks for a password (Linux, or a Mac app folder the user cannot write).
    pub password_required: bool,
    /// False for a build that cannot update itself at all (a dev run, a build with no update
    /// manifest).
    pub supported: bool,
    /// The newer version found, downloading, downloaded or blocked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Markdown release notes for `version`, normalized to a flat string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_notes: Option<String>,
    /// When `version` was published, an ISO 8601 string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    /// When the last check finished, an ISO 8601 string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_checked_at: Option<String>,
    /// While `waiting`: how many agents are still working.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_agent_count: Option<Number>,
    /// While `blocked`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<UpdateBlockedInfo>,
}

/// What pressing "Restart to update" did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateInstallAnswer {
    /// The install begins now.
    Restarting,
    /// It begins when no agent works any more.
    Waiting,
    /// There is nothing to install, or it cannot be installed.
    Unavailable,
}

/// One published release, as the Updates page lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseHistoryEntry {
    /// Without a leading `v`.
    pub version: String,
    /// ISO 8601.
    pub published_at: String,
    /// The release's markdown notes.
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ReleaseHistoryResult {
    Ok {
        ok: Is<true>,
        releases: Vec<ReleaseHistoryEntry>,
    },
    Failed {
        ok: Is<false>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnnouncementLink {
    pub label: String,
    /// https:// only; the parser drops links with any other scheme.
    pub url: String,
    /// Render a large scannable QR code for this link on the Announcements page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qr: Option<bool>,
}

/// One titled message inside an announcement, for announcements that carry several at once (e.g. an
/// iOS status and an Android status, each with its own links).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AnnouncementSection {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// Markdown, like the announcement body.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub links: Option<Vec<AnnouncementLink>>,
}

string_enum! {
    pub enum AnnouncementPlatform {
        Win32 = "win32",
        Darwin = "darwin",
        Linux = "linux",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Announcement {
    /// Stable unique id, e.g. 'mobile-closed-test-2026-08'.
    pub id: String,
    /// The announcement's heading on the page and on its Earlier card.
    pub title: String,
    /// Markdown body for the Announcements page.
    pub body: String,
    /// External links rendered as buttons after the body (with a large QR code above any link
    /// flagged `qr: true`).
    pub links: Vec<AnnouncementLink>,
    /// Optional titled sub-messages rendered after the body and its links.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sections: Option<Vec<AnnouncementSection>>,
    /// Inclusive semver floor/ceiling on the running app version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_version: Option<String>,
    /// Electron process.platform values.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platforms: Option<Vec<OrUnknown<AnnouncementPlatform>>>,
    /// ISO 8601 UTC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    /// Higher wins when several are active.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Number>,
}

/// One archived announcement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnouncementArchiveEntry {
    pub announcement: Announcement,
    /// ISO 8601 UTC: when this client first saw it in its targeted active set.
    pub first_seen_at: String,
    /// ISO 8601 UTC when the Announcements page first showed it in full; null = unread.
    #[serde(deserialize_with = "required")]
    pub read_at: Option<String>,
}

/// The `announcements:changed` push payload: the archive after a poll that changed the active set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnnouncementsChangedPayload {
    pub history: Vec<AnnouncementArchiveEntry>,
}
