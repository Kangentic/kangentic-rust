//! `browser-capture-file.ts`: the files the browser tools write for an agent, and the ones it gives them.
//!
//! A capture is written on this computer. An agent on a host gets a copy there, because it can open no file
//! here.

use std::path::Path;
use std::sync::{Arc, LazyLock};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::Timestamp;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_agent_common::shared::path_containment::relative_stays_inside;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_browser_cdp::{
    FileReason, ImageFormat, Screenshot, ScreenshotImage, ShotFiles, file_url, prune_shots,
};
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_remote_hosts::files::host_transfer::{
    HOST_NOT_AVAILABLE, HostAccess, HostFileRead, ProjectHosts, read_host_bytes, write_host_bytes,
};
use kangentic_shared_domain::js::{encode_uri_component, round, stringify_pretty, to_iso_string};
use kangentic_shared_types::ValueLocation;
use regex::Regex;
use serde::Serialize;
use serde_json::Value;

use crate::error::ToolError;
use crate::js::{filled, pattern};
use crate::request::tool_result::ScreenshotAnswer;

const MEGABYTE: u64 = 1024 * 1024;
const MAX_DROPPED_FILE_MEGABYTES: u64 = 50;
const MAX_DROP_AGE_MS: i64 = 24 * 60 * 60 * 1000;

/// Said of the screenshot tools.
pub const CAPTURE_COPY_DESCRIPTION: &str = " On a project on this computer the image is also written to a \
    Kangentic captures folder inside your working directory, and `filePath` in the metadata names it. To copy \
    or publish the image, copy `filePath`, never the path your client names for the image, which can need \
    approval to read.";

static UNSAFE_NAME_CHARACTERS: LazyLock<Regex> = LazyLock::new(|| pattern(r#"[\\/:*?"<>|\p{Cc}]"#));
static WINDOWS_DEVICE_NAME: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(?i:con|prn|aux|nul|com[0-9]|lpt[0-9])(?:\.|$)"));

/// What a capture is of. Its file name starts with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapturePrefix {
    Screenshot,
    Element,
    Dom,
    Eval,
    Artifact,
}

impl CapturePrefix {
    const ALL: [Self; 5] = [
        Self::Screenshot,
        Self::Element,
        Self::Dom,
        Self::Eval,
        Self::Artifact,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Screenshot => "screenshot",
            Self::Element => "element",
            Self::Dom => "dom",
            Self::Eval => "eval",
            Self::Artifact => "artifact",
        }
    }
}

fn is_browser_capture_file(name: &str) -> bool {
    CapturePrefix::ALL.iter().any(|prefix| {
        name.strip_prefix(prefix.as_str())
            .is_some_and(|rest| rest.starts_with('-'))
    })
}

/// Who captures, and where it works.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaptureCaller {
    pub project_id: String,
    pub project_path: Option<String>,
    pub session_id: Option<String>,
    /// The folder on this computer the session works in, or the one that stands in for it.
    pub session_cwd: Option<String>,
}

/// `text`, when it can be a folder's name as it is.
fn safe_segment(text: &str) -> Option<&str> {
    let is_safe =
        |character: char| character.is_ascii_alphanumeric() || matches!(character, '_' | '-');
    filled(Some(text)).filter(|text| text.chars().all(is_safe))
}

/// Where the captures of `caller` go: inside the folder it works in when it has one, because an agent may read
/// there without asking.
#[must_use]
pub fn browser_capture_directory(
    caller: &CaptureCaller,
    platform: Platform,
    temp_folder: &str,
) -> String {
    let project_path = filled(caller.project_path.as_deref());
    let session = caller.session_id.as_deref().and_then(safe_segment);
    if let (Some(session), Some(cwd)) = (session, filled(caller.session_cwd.as_deref())) {
        if let Some(project_path) = project_path {
            let captures =
                platform.join(&[project_path, ".kangentic", "sessions", session, "captures"]);
            let relative = platform.relative(cwd, &captures);
            if relative.is_empty() || relative_stays_inside(&relative, platform) {
                return captures;
            }
        }
        return platform.join(&[cwd, ".kangentic", "captures", session]);
    }
    if let Some(project_path) = project_path {
        return platform.join(&[project_path, ".kangentic", "captures", "shared"]);
    }
    let project = safe_segment(&caller.project_id).unwrap_or("project");
    platform.join(&[temp_folder, "kangentic-captures", project])
}

/// A capture where its agent can open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveredCapture {
    pub file_path: String,
    pub file_uri: String,
    pub bytes: usize,
    pub location: ValueLocation,
    /// The file on this computer, when the agent's is on a host.
    pub local_file_path: Option<String>,
}

/// What an agent reads of a file it asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureFileFields {
    pub file_path: String,
    pub bytes: usize,
    pub location: ValueLocation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_file_path: Option<String>,
}

impl From<DeliveredCapture> for CaptureFileFields {
    fn from(delivered: DeliveredCapture) -> Self {
        Self {
            file_path: delivered.file_path,
            bytes: delivered.bytes,
            location: delivered.location,
            local_file_path: delivered.local_file_path,
        }
    }
}

/// A picture the agent got, as a file on this computer too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureCopy {
    pub file_path: String,
    pub file_uri: String,
}

/// Files of a host, brought to this computer for a page to receive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FetchedFiles {
    pub local_paths: Vec<String>,
    pub failures: Vec<String>,
}

/// The name a file of a host gets here, where some names cannot be written.
#[must_use]
pub fn dropped_file_name(host_path: &str) -> String {
    let name = host_path.rsplit('/').next().unwrap_or_default();
    let name = UNSAFE_NAME_CHARACTERS.replace_all(name, "_");
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() {
        "file".to_owned()
    } else if WINDOWS_DEVICE_NAME.is_match(name) {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

/// What a value from a page is written to a file as, and the ending of its name.
#[must_use]
pub fn evaluated_value_text(value: &Value) -> (String, &'static str) {
    match value {
        Value::String(text) => (text.clone(), "txt"),
        other => (stringify_pretty(other), "json"),
    }
}

fn host_file_uri(host_path: &str) -> String {
    let segments: Vec<_> = host_path.split('/').map(encode_uri_component).collect();
    format!("file://{}", segments.join("/"))
}

const fn extension_of(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Png => "png",
    }
}

fn thrown(error: &HostError) -> ToolError {
    ToolError(Caught::named(&error.error.name, &error.to_string()))
}

fn hex([first, second, third]: [u8; 3]) -> String {
    format!("{first:02x}{second:02x}{third:02x}")
}

/// A capture on this computer.
struct SavedCapture {
    directory: String,
    file_path: String,
    /// Older captures that went to make room, by name.
    pruned: Vec<String>,
}

/// What the captures of one caller are made with.
pub struct CaptureParts {
    /// Who captures, asked at each capture, because the session's folder can change.
    pub caller: Arc<dyn Fn() -> Result<CaptureCaller, ToolError> + Send + Sync>,
    pub shots: Arc<dyn ShotFiles>,
    pub files: Arc<dyn Files>,
    pub clock: Arc<dyn Clock>,
    pub hosts: ProjectHosts,
    /// `os.tmpdir()`
    pub temp_folder: String,
}

/// The files of one caller's browser tools.
#[derive(Clone)]
pub struct Captures(Arc<CaptureParts>);

impl Captures {
    #[must_use]
    pub fn new(parts: CaptureParts) -> Self {
        Self(Arc::new(parts))
    }

    fn platform(&self) -> Platform {
        self.0.hosts.platform
    }

    fn directory(&self, caller: &CaptureCaller) -> String {
        browser_capture_directory(caller, self.platform(), &self.0.temp_folder)
    }

    /// Does work that waits for the disk.
    async fn on_disk<Output: Send + 'static>(
        &self,
        work: impl FnOnce(&Self) -> Result<Output, HostError> + Send + 'static,
    ) -> Result<Output, HostError> {
        let captures = self.clone();
        let done = tokio::task::spawn_blocking(move || work(&captures));
        done.await
            .unwrap_or_else(|error| Err(HostError::new(error.to_string())))
    }

    /// The host the project of `caller` is on, and the way its paths read there.
    fn host_of(&self, caller: &CaptureCaller) -> Result<Option<(AgentPaths, String)>, ToolError> {
        let Some(project_path) = filled(caller.project_path.as_deref()) else {
            return Ok(None);
        };
        let paths = self.0.hosts.paths_of(project_path);
        let paths = paths.map_err(|error| thrown(&error))?;
        let host = paths.host_id.clone().filter(|host| !host.is_empty());
        Ok(host.map(|host| (paths, host)))
    }

    fn access(&self, host_id: &str) -> Option<Arc<dyn HostAccess>> {
        (self.0.hosts.access)(host_id)
    }

    /// Writes a new file into `directory`, after clearing out old ones.
    fn write(
        &self,
        directory: String,
        prefix: CapturePrefix,
        extension: &str,
        content: &[u8],
    ) -> Result<SavedCapture, HostError> {
        let (shots, folder) = (&*self.0.shots, Path::new(&directory));
        let names = || -> Result<Vec<String>, HostError> {
            let files = shots.files(folder);
            let files = files.map_err(|error| HostError::file(&error, "scandir", &directory))?;
            let names = files
                .iter()
                .map(|file| file.name.to_string_lossy().into_owned());
            Ok(names.collect())
        };
        shots
            .create_folder(folder)
            .map_err(|error| HostError::file(&error, "mkdir", &directory))?;
        let before = names()?;
        let now = Timestamp::from_millisecond(self.0.clock.now_ms()).unwrap_or_default();
        prune_shots(shots, now, folder, is_browser_capture_file);
        let remaining = names()?;
        let mut pruned = before;
        pruned.retain(|name| !remaining.contains(name));
        let stamp = to_iso_string(now).replace([':', '.'], "-");
        let name = format!(
            "{}-{stamp}-{}.{extension}",
            prefix.as_str(),
            hex(shots.random())
        );
        let file_path = self.platform().join(&[&directory, &name]);
        shots
            .write(Path::new(&file_path), content)
            .map_err(|error| HostError::file(&error, "open", &file_path))?;
        Ok(SavedCapture {
            directory,
            file_path,
            pruned,
        })
    }

    /// Writes a capture where the caller can open it: on this computer, and for a project on a host, there too.
    ///
    /// # Errors
    /// When it cannot be written, or the host cannot be reached.
    pub async fn save(
        &self,
        prefix: CapturePrefix,
        extension: &'static str,
        content: Vec<u8>,
    ) -> Result<DeliveredCapture, ToolError> {
        let caller = (self.0.caller)()?;
        let directory = self.directory(&caller);
        let content = Arc::new(content);
        let written = Arc::clone(&content);
        let saved = self
            .on_disk(move |captures| captures.write(directory, prefix, extension, &written))
            .await
            .map_err(|error| thrown(&error))?;
        self.deliver(saved, &caller, &content).await
    }

    async fn deliver(
        &self,
        saved: SavedCapture,
        caller: &CaptureCaller,
        content: &[u8],
    ) -> Result<DeliveredCapture, ToolError> {
        let Some((paths, host_id)) = self.host_of(caller)? else {
            return Ok(DeliveredCapture {
                file_uri: file_url(&saved.file_path),
                file_path: saved.file_path,
                bytes: content.len(),
                location: ValueLocation::Local,
                local_file_path: None,
            });
        };
        let Some(access) = self.access(&host_id) else {
            return Err(ToolError::new(HOST_NOT_AVAILABLE));
        };
        let host_path = paths.to_agent(&saved.file_path);
        write_host_bytes(&*access, &host_path, content, None, None)
            .await
            .map_err(|error| thrown(&error))?;
        if !saved.pruned.is_empty() {
            let on_host =
                |name: &String| paths.to_agent(&self.platform().join(&[&saved.directory, name]));
            let removing = access.remove_files(saved.pruned.iter().map(on_host).collect());
            // One left on the host only takes up room there.
            tokio::spawn(async move { drop(removing.await) });
        }
        Ok(DeliveredCapture {
            file_uri: host_file_uri(&host_path),
            file_path: host_path,
            bytes: content.len(),
            location: ValueLocation::Host,
            local_file_path: Some(saved.file_path),
        })
    }

    /// Writes a screenshot to a file, because the caller asked for one. One in a file already stays there.
    ///
    /// # Errors
    /// When it cannot be written, or the host cannot be reached.
    pub async fn save_screenshot(
        &self,
        prefix: CapturePrefix,
        mut shot: Screenshot,
    ) -> Result<ScreenshotAnswer, ToolError> {
        let ScreenshotImage::Inline { base64 } = &shot.image else {
            return Ok(shot.into());
        };
        let bytes = STANDARD.decode(base64);
        let bytes = bytes.map_err(|error| ToolError::new(&error.to_string()))?;
        let delivered = self.save(prefix, extension_of(shot.format), bytes).await?;
        shot.image = ScreenshotImage::File {
            file_path: delivered.file_path,
            file_uri: delivered.file_uri,
            reason: FileReason::Requested,
        };
        Ok(ScreenshotAnswer {
            shot,
            location: Some(delivered.location),
            local_file_path: delivered.local_file_path,
        })
    }

    /// Writes a picture the agent gets anyway to a file it may open, on a project on this computer. `None` when
    /// there is no such file.
    ///
    /// # Errors
    /// When nobody can say who the caller is.
    pub async fn copy_screenshot(
        &self,
        prefix: CapturePrefix,
        shot: &Screenshot,
    ) -> Result<Option<CaptureCopy>, ToolError> {
        let caller = (self.0.caller)()?;
        if caller.project_path.is_none() || self.host_of(&caller)?.is_some() {
            return Ok(None);
        }
        let platform = self.platform();
        let directory = platform.join(&[&self.directory(&caller), "copies"]);
        let extension = extension_of(shot.format);
        let image = shot.image.clone();
        let copied = self.on_disk(move |captures| {
            let bytes = match image {
                ScreenshotImage::Inline { base64 } => STANDARD
                    .decode(base64)
                    .ok()
                    .filter(|bytes| !bytes.is_empty()),
                ScreenshotImage::File { file_path, .. } => {
                    let folder = platform.dirname(&file_path);
                    let is_shot = platform.basename(&folder) == "devtools-shots";
                    is_shot
                        .then(|| captures.0.files.read(&file_path).ok())
                        .flatten()
                }
            };
            let Some(bytes) = bytes else {
                return Ok(None);
            };
            captures
                .write(directory, prefix, extension, &bytes)
                .map(Some)
        });
        // The agent has the picture itself.
        let saved = copied.await.ok().flatten();
        Ok(saved.map(|saved| CaptureCopy {
            file_uri: file_url(&saved.file_path),
            file_path: saved.file_path,
        }))
    }

    /// Removes the folders of files that were brought here over a day ago.
    fn prune_old_drops(&self, directory: &str) {
        let files = &self.0.files;
        let oldest = i128::from(self.0.clock.now_ms() - MAX_DROP_AGE_MS) * 1_000_000;
        for name in files.names_in(directory).unwrap_or_default() {
            let folder = self.platform().join(&[directory, &name]);
            let is_old_drop = name.starts_with("drop-")
                && files.link_stat(&folder).is_ok_and(|stat| {
                    stat.kind == EntryKind::Directory && stat.modified_ns < oldest
                });
            if is_old_drop {
                // Tried again before the next ones.
                let _ = files.remove_tree(&folder);
            }
        }
    }

    /// Brings files of the project's host here. `None` for a project on this computer, whose paths are good as
    /// they are.
    ///
    /// # Errors
    /// When nobody can say who the caller is. A file that did not come is one of the failures.
    pub async fn fetch_files_from_host(
        &self,
        host_paths: &[String],
    ) -> Result<Option<FetchedFiles>, ToolError> {
        let caller = (self.0.caller)()?;
        let directory = self.directory(&caller);
        let Some((_, host_id)) = self.host_of(&caller)? else {
            return Ok(None);
        };
        let mut fetched = FetchedFiles::default();
        let Some(access) = self.access(&host_id) else {
            let failures = host_paths
                .iter()
                .map(|path| format!("{path}: {HOST_NOT_AVAILABLE}"));
            fetched.failures = failures.collect();
            return Ok(Some(fetched));
        };
        let target = {
            let made = self.on_disk(move |captures| {
                captures.prune_old_drops(&directory);
                let folder = format!("drop-{}", hex(captures.0.shots.random()));
                Ok(captures.platform().join(&[&directory, &folder]))
            });
            made.await.map_err(|error| thrown(&error))?
        };
        for (index, host_path) in host_paths.iter().enumerate() {
            let folder = self.platform().join(&[&target, &index.to_string()]);
            match self.fetch_file(&*access, host_path, folder).await {
                Ok(local_path) => fetched.local_paths.push(local_path),
                Err(reason) => fetched.failures.push(format!("{host_path}: {reason}")),
            }
        }
        Ok(Some(fetched))
    }

    async fn fetch_file(
        &self,
        access: &dyn HostAccess,
        host_path: &str,
        folder: String,
    ) -> Result<String, HostError> {
        let most = MAX_DROPPED_FILE_MEGABYTES * MEGABYTE;
        let bytes = match read_host_bytes(access, host_path, most, None).await? {
            HostFileRead::Bytes(bytes) => bytes,
            HostFileRead::Missing => return Err(HostError::new("no such file on the host")),
            HostFileRead::TooLarge(size) => {
                let megabytes = round(size as f64 / MEGABYTE as f64);
                return Err(HostError::new(format!(
                    "{megabytes}MB, past the {MAX_DROPPED_FILE_MEGABYTES}MB a drop carries"
                )));
            }
        };
        let local_path = self
            .platform()
            .join(&[&folder, &dropped_file_name(host_path)]);
        self.on_disk(move |captures| {
            let files = &captures.0.files;
            files
                .create_directories(&folder)
                .map_err(|error| HostError::file(&error, "mkdir", &folder))?;
            files
                .write(&local_path, &bytes)
                .map_err(|error| HostError::file(&error, "open", &local_path))?;
            Ok(local_path)
        })
        .await
    }
}
