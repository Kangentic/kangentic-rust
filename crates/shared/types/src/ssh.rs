//! SSH hosts and the projects on them.

use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{Number, ProjectFolderLeft, Secret};

string_enum! {
    /// Which machine a path, URL, pid or port in a tool's answer belongs to: the host an agent
    /// works on, or this computer.
    pub enum ValueLocation {
        Host = "host",
        Local = "local",
    }
}

/// Where a remote project's repo lives (#913).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRemote {
    pub host_id: String,
    /// An absolute folder on the host.
    pub path: String,
}

/// A Linux machine Kangentic runs agents on over SSH (#913).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SshHost {
    pub id: String,
    /// What the user calls it.
    pub name: String,
    /// What `ssh` is given: a name from the user's SSH config, `user@host`, or an `ssh://` URL.
    pub destination: String,
    /// A private key file this host signs in with (a chosen key, copied, or one Kangentic created),
    /// or null for the user's own SSH setup.
    #[serde(deserialize_with = "required")]
    pub key_path: Option<String>,
    /// Kangentic made the key at `key_path` and deletes it, and its line on the host, when the host
    /// is removed.
    pub key_created: bool,
    pub created_at: String,
    /// Set when the host was removed: its row is kept so adding the same address again brings its
    /// projects back.
    #[serde(deserialize_with = "required")]
    pub removed_at: Option<String>,
    /// Added back after a removal, with its projects not started yet: they start with its first
    /// connection, a restart between included.
    pub reveal_pending: bool,
}

string_enum! {
    /// Where a host's connection stands, for the settings row and a project's chip.
    pub enum SshHostConnectionState {
        Connecting = "connecting",
        Connected = "connected",
        Reconnecting = "reconnecting",
        Unreachable = "unreachable",
        Stopped = "stopped",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshHostStatus {
    pub host: SshHost,
    pub state: SshHostConnectionState,
    /// ssh's or the helper's own words about the state, shown as given, or null.
    #[serde(deserialize_with = "required")]
    pub detail: Option<String>,
    /// UTC ISO time the state last changed, or null before the first.
    #[serde(deserialize_with = "required")]
    pub since: Option<String>,
    /// How many Kangentic projects live on this host.
    pub project_count: Number,
}

/// The Kangentic program on a host: which version, how long it has run, how many terminals it
/// holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshHostProgram {
    /// The program's version, or null when the host cannot tell.
    #[serde(deserialize_with = "required")]
    pub version: Option<String>,
    /// This app's version, so the row can say when the host's program is an older one.
    #[serde(deserialize_with = "required")]
    pub app_version: Option<String>,
    /// UTC ISO time the program started.
    pub started_at: String,
    /// Terminals the program holds that are still running.
    pub live_sessions: Number,
    /// Versions of the program installed on the host, oldest first.
    pub installed_versions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SshClientStatus {
    pub found: bool,
    /// ssh's own version line, such as `OpenSSH_9.5p1`.
    #[serde(deserialize_with = "required")]
    pub version: Option<String>,
    #[serde(deserialize_with = "required")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshHostKeyProbe {
    pub hostname: String,
    pub port: Number,
    pub key_type: String,
    /// `SHA256:...`, the form a terminal prints.
    pub fingerprint: String,
    /// For a host whose key changed: the fingerprint the user trusted before, when known.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub previous_fingerprint: Option<Option<String>>,
}

/// How Kangentic signs in to a host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "method",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum SshSignIn {
    Config,
    KeyFile { key_file_path: String },
    CreateKey { password: Secret },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshHostAddInput {
    pub name: String,
    pub destination: String,
    pub sign_in: SshSignIn,
    /// The fingerprint the user saw and agreed to.
    pub expected_fingerprint: String,
}

/// What the host row's edit form saves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshHostUpdateInput {
    pub name: String,
    pub destination: String,
    /// Required with a new address: the fingerprint the user saw and agreed to for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_fingerprint: Option<String>,
    /// Set to change how Kangentic signs in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<SshSignIn>,
}

/// A named host in the user's `~/.ssh/config`, offered as an address in Add host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigHost {
    /// What the `Host` line names: the address to type, which `ssh` resolves.
    pub alias: String,
    /// Its `HostName`, when the block has one.
    #[serde(deserialize_with = "required")]
    pub host_name: Option<String>,
    /// Its `User`, when the block has one.
    #[serde(deserialize_with = "required")]
    pub user: Option<String>,
}

/// One folder inside a listed directory on a host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshDirectoryEntry {
    pub name: String,
    /// Whether it is a git repository, so the picker can tag it.
    pub is_git_repo: bool,
}

/// The folders directly inside one directory on a host, for the Directory field's suggestions and
/// its Browse list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshDirectoryListing {
    /// The directory as the host resolved it.
    pub path: String,
    /// False for a directory outside the user's home, which Kangentic does not work in and does not
    /// list.
    pub inside_home: bool,
    /// False when the directory is not there, as a half-typed path is not.
    pub exists: bool,
    /// Visible folders only, sorted by name.
    pub entries: Vec<SshDirectoryEntry>,
    /// True when the directory holds more folders than `entries` shows.
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshRemoteFolderProbe {
    pub exists: bool,
    /// The folder as the host resolved it, when it exists.
    pub path: String,
    pub is_git_repo: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SshHostCreateInput {
    pub name: String,
    pub destination: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub key_path: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_created: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshClearHostDataResult {
    /// One entry per project whose folder is still on this computer.
    pub folders_left: Vec<ProjectFolderLeft>,
}
