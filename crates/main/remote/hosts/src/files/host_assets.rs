//! `src/main/remote/host-assets.ts`: the archives of the host's program that this build knows of. One that
//! is not in the app is downloaded, and only kept when it is the one this build was made with.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::files::is_not_found;
use kangentic_agent_common::{Platform, SharedAnswer};
use kangentic_remote_link::Later;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::host_installer::{HostArch, HostAsset};
use kangentic_shared_types::Number;
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::Url;

use crate::disk::Disk;
use crate::error::{HostError, Result};
use crate::{blocking, lock, share};

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const HASHED_AT_ONCE: u64 = 64 * 1024;

pub const HOST_PROGRAM_MISMATCH_ERROR_NAME: &str = "HostProgramMismatchError";

pub struct HostAssetsResult {
    pub assets: Vec<HostAsset>,
    /// What is wrong with the list, for the log and for the person who wants a host.
    pub problem: Option<String>,
}

/// A server's answer.
pub struct DownloadAnswer {
    pub status: u16,
    pub body: Later<Result<Vec<u8>>>,
}

/// `fetch(url)`, which the time limit ends.
pub type Download = Arc<dyn Fn(&str, Duration) -> Later<Result<DownloadAnswer>> + Send + Sync>;

struct Program {
    disk: Arc<dyn Disk>,
    download: Download,
    /// By where the file goes, so two hosts that need one archive wait for one download.
    in_flight: Mutex<HashMap<String, SharedAnswer<Result<()>>>>,
}

/// Finds the host's program.
#[derive(Clone)]
pub struct HostPrograms {
    program: Arc<Program>,
    platform: Platform,
    /// Where a downloaded archive is kept. Without it nothing is downloaded.
    cache_directory: Option<String>,
}

/// One archive to get.
#[derive(Debug, Clone, PartialEq)]
pub struct DownloadOptions {
    pub url: String,
    pub destination: String,
    pub sha256: String,
    pub expected_size: Option<f64>,
}

/// `String(value)` of a value from JSON. `None` is a key that is not there.
fn shown(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_owned(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Object(_)) => "[object Object]".to_owned(),
        Some(Value::Number(number)) => Number::new(number.as_f64().unwrap_or_default()).to_string(),
        Some(Value::Array(members)) => {
            let member = |member: &Value| match member {
                Value::Null => String::new(),
                member => shown(Some(member)),
            };
            members.iter().map(member).collect::<Vec<_>>().join(",")
        }
        Some(value) => value.to_string(),
    }
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl HostPrograms {
    #[must_use]
    pub fn new(
        disk: Arc<dyn Disk>,
        platform: Platform,
        cache_directory: Option<String>,
        download: Download,
    ) -> Self {
        let program = Program {
            disk,
            download,
            in_flight: Mutex::default(),
        };
        Self {
            program: Arc::new(program),
            platform,
            cache_directory,
        }
    }

    /// `readHostAssets`: what `manifest.json` in the folder lists for this version of the app.
    #[must_use]
    pub fn read(&self, directory: &str, app_version: &str) -> HostAssetsResult {
        let none = |problem: String| HostAssetsResult {
            assets: Vec::new(),
            problem: Some(problem),
        };
        let manifest_path = self.platform.join(&[directory, "manifest.json"]);
        let manifest: Value = match self.program.disk.read_text(&manifest_path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(manifest) => manifest,
                Err(error) => {
                    return none(format!(
                        "The host program's manifest could not be read: {error}"
                    ));
                }
            },
            Err(error) if is_not_found(&error) => {
                return none(format!("No host program: {manifest_path} does not exist."));
            }
            Err(error) => {
                let error = HostError::file(&error, "open", &manifest_path);
                return none(format!(
                    "The host program's manifest could not be read: {error}"
                ));
            }
        };
        if !(manifest.is_object() || manifest.is_array()) {
            return none("The host program manifest is not an object.".to_owned());
        }
        let version = manifest.get("version");
        if version.and_then(Value::as_str) != Some(app_version) {
            let version = shown(version);
            return none(format!(
                "The host program is for version {version}, and this app is {app_version}."
            ));
        }
        let Some(Value::Array(entries)) = manifest.get("assets") else {
            return none("The host program manifest lists no files.".to_owned());
        };
        let (mut assets, mut problems) = (Vec::new(), Vec::new());
        for entry in entries {
            match self.asset_of(entry, directory, app_version) {
                Ok(asset) => assets.push(asset),
                Err(problem) => problems.push(problem),
            }
        }
        let problem = (!problems.is_empty()).then(|| {
            format!(
                "The host program manifest has a problem: {}.",
                problems.join("; ")
            )
        });
        HostAssetsResult { assets, problem }
    }

    fn asset_of(
        &self,
        entry: &Value,
        directory: &str,
        version: &str,
    ) -> std::result::Result<HostAsset, String> {
        if !(entry.is_object() || entry.is_array()) {
            return Err("an entry is not an object".to_owned());
        }
        let text = |key: &str| entry.get(key).and_then(Value::as_str);
        let (arch, name) = match text("arch") {
            Some("x64") => (HostArch::X64, "x64"),
            Some("arm64") => (HostArch::Arm64, "arm64"),
            _ => {
                return Err(format!(
                    "an entry names the CPU {}",
                    shown(entry.get("arch"))
                ));
            }
        };
        let is_plain =
            |file: &&str| !matches!(*file, "" | "." | "..") && !file.contains(['\\', '/']);
        let file = text("file")
            .filter(is_plain)
            .ok_or_else(|| format!("the {name} entry's file name is not a plain file name"))?;
        let sha256 = text("sha256")
            .filter(|sha256| is_sha256(sha256))
            .ok_or_else(|| format!("the {name} entry's checksum is not a lowercase SHA-256"))?;
        let asset = |path: &str, prepare| HostAsset {
            version: version.to_owned(),
            sha256: sha256.to_owned(),
            arch,
            file_path: PathBuf::from(path),
            prepare,
        };
        let local_path = self.platform.join(&[directory, file]);
        if self.program.disk.exists(&local_path) {
            return Ok(asset(&local_path, None));
        }
        let (Some(url), Some(cache)) = (
            text("url"),
            self.cache_directory
                .as_deref()
                .filter(|cache| !cache.is_empty()),
        ) else {
            return Err(format!("{file} is listed but missing"));
        };
        if !url.starts_with("https://") {
            return Err(format!("the {name} entry's download address is not https"));
        }
        let destination = self.platform.join(&[cache, version, file]);
        let options = DownloadOptions {
            url: url.to_owned(),
            destination: destination.clone(),
            sha256: sha256.to_owned(),
            expected_size: entry
                .get("size")
                .and_then(Value::as_f64)
                .filter(|size| *size > 0.0),
        };
        let programs = self.clone();
        let prepare = Arc::new(move || -> Later<std::result::Result<(), RemoteError>> {
            let download = programs.download_verified(options.clone());
            Box::pin(async move { download.await.map_err(|error| *error.error) })
        });
        Ok(asset(&destination, Some(prepare)))
    }

    /// Downloads the archive unless it is there already.
    pub fn download_verified(&self, options: DownloadOptions) -> SharedAnswer<Result<()>> {
        let mut in_flight = lock(&self.program.in_flight);
        if let Some(running) = in_flight.get(&options.destination) {
            return running.clone();
        }
        let destination = options.destination.clone();
        let (program, platform) = (self.program.clone(), self.platform);
        let download = share(async move {
            let outcome = fetch_verified(&program, platform, &options).await;
            lock(&program.in_flight).remove(&options.destination);
            outcome
        });
        in_flight.insert(destination, download.clone());
        download
    }
}

/// `None` when it cannot be read.
fn sha256_of_file(disk: &dyn Disk, path: &str) -> Option<String> {
    let mut file = disk.open_to_read(path).ok()?;
    let mut hash = Sha256::new();
    let mut offset = 0;
    loop {
        let chunk = file.read_at(offset, HASHED_AT_ONCE).ok()?;
        if chunk.is_empty() {
            return Some(hex(&hash.finalize()));
        }
        hash.update(&chunk);
        offset += chunk.len() as u64;
    }
}

async fn fetch_verified(
    program: &Arc<Program>,
    platform: Platform,
    options: &DownloadOptions,
) -> Result<()> {
    let (disk, destination, wanted) = (
        program.disk.clone(),
        options.destination.clone(),
        options.sha256.clone(),
    );
    let folder = platform.dirname(&destination);
    let is_there = blocking(move || -> Result<bool> {
        if sha256_of_file(&*disk, &destination) == Some(wanted) {
            return Ok(true);
        }
        let made = disk.create_directories(&folder);
        made.map(|()| false)
            .map_err(|error| HostError::file(&error, "mkdir", &folder))
    });
    if is_there.await? {
        return Ok(());
    }
    let host = host_of(&options.url).ok_or_else(|| HostError::named("TypeError", "Invalid URL"))?;
    let answer = (program.download)(&options.url, DOWNLOAD_TIMEOUT)
        .await
        .map_err(|error| {
            HostError::new(format!(
                "Could not download the host program from {host}: {error}"
            ))
            .with_cause(error)
        })?;
    if !(200..300).contains(&answer.status) {
        let status = answer.status;
        return Err(HostError::refusal(format!(
            "Could not download the host program: {host} answered {status}."
        )));
    }
    let bytes = answer.body.await?;
    let mismatch =
        |message: String| Err(HostError::named(HOST_PROGRAM_MISMATCH_ERROR_NAME, message));
    let length = bytes.len();
    if let Some(expected) = options
        .expected_size
        .filter(|expected| length as f64 != *expected)
    {
        return mismatch(format!(
            "The host program downloaded is {length} bytes and its manifest says {expected}, so it was not kept."
        ));
    }
    let (disk, destination, sha256) = (
        program.disk.clone(),
        options.destination.clone(),
        options.sha256.clone(),
    );
    let kept = blocking(move || -> Result<bool> {
        if hex(&Sha256::digest(&bytes)) != sha256 {
            return Ok(false);
        }
        let partial = format!("{destination}.part");
        disk.write_with_mode(&partial, &bytes, 0o600)
            .map_err(|error| HostError::file(&error, "open", &partial))?;
        disk.rename(&partial, &destination)
            .map_err(|error| HostError::rename(&error, &partial, &destination))?;
        Ok(true)
    });
    if kept.await? {
        return Ok(());
    }
    mismatch("The host program downloaded does not match the checksum this build of Kangentic carries, so it was not kept or sent to the host.".to_owned())
}

/// `new URL(url).host`
fn host_of(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let host = url.host_str()?;
    Some(
        url.port()
            .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}")),
    )
}

#[cfg(test)]
mod tests;
