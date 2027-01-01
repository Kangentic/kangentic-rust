//! A project's folder on its host, through one `sh` script and the file transfers of `kangentic-remote-hosts`.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_remote_hosts::disk::Disk;
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::files::host_transfer::{
    HOST_TRANSFER_ERROR_NAME, HostCommandAccess, HostFileRead, copy_host_file, read_host_bytes,
    read_host_range, write_host_bytes, write_host_file_from,
};
use kangentic_remote_link::protocol::messages::HostCommandRequest;
use kangentic_shared_content::artifacts::local_artifacts::ARTIFACTS_FOLDER;
use kangentic_shared_domain::js;
use kangentic_shared_types::ValueLocation;
use regex::Regex;

use super::{
    ArtifactCopySource, ArtifactDirEntry, ArtifactFileHash, ArtifactFs, ArtifactReadHandle,
    is_inside_root,
};
use crate::error::{Result, host_failed};
use kangentic_app_access::PartError;

mod folder_script;
pub use folder_script::FOLDER_SCRIPT;

const HOST_SCRIPT_TIMEOUT_MS: f64 = 60_000.0;
const LINE_PREFIX: &str = "KG:";

/// What a script on the host answered: its lines that start with `KG:`, without that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostScriptOutcome {
    pub lines: Vec<String>,
    pub code: Option<i64>,
    pub stderr: String,
}

#[track_caller]
pub(crate) fn transfer_failed(message: impl Into<String>) -> PartError {
    host_failed(&HostError::named(HOST_TRANSFER_ERROR_NAME, message))
}

/// Runs a script on the host. `what` says what it does, for an error.
///
/// # Errors
/// When the host cannot be reached, or does not run it to its end.
pub async fn run_host_script(
    access: &dyn HostCommandAccess,
    script: &str,
    script_name: &str,
    arguments: &[&str],
    what: &str,
) -> Result<HostScriptOutcome> {
    let mut args = vec!["-c".to_owned(), script.to_owned(), script_name.to_owned()];
    args.extend(arguments.iter().map(|argument| (*argument).to_owned()));
    let request = HostCommandRequest {
        file: "sh".to_owned(),
        args,
        cwd: None,
        env: None,
        stdin: None,
        stdin_close_after_reply_id: None,
        timeout_ms: HOST_SCRIPT_TIMEOUT_MS.into(),
    };
    let result = access.run_command(request).await.map_err(|error| {
        let message = format!(
            "The host could not be reached to {what}: {}",
            error.message()
        );
        host_failed(&HostError::named(HOST_TRANSFER_ERROR_NAME, message).with_cause(error))
    })?;
    if let Some(error) = result.error.filter(|error| !error.is_empty()) {
        return Err(transfer_failed(format!(
            "The host could not {what}: {error}"
        )));
    }
    if result.timed_out {
        return Err(transfer_failed(format!(
            "The host took too long to {what}."
        )));
    }
    let lines = result
        .stdout
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .filter_map(|line| line.strip_prefix(LINE_PREFIX))
        .map(str::to_owned)
        .collect();
    Ok(HostScriptOutcome {
        lines,
        code: result.code,
        stderr: result.stderr,
    })
}

fn says(lines: &[String], word: &str) -> bool {
    lines.iter().any(|line| line == word)
}

/// One folder under the `.kangentic/` of a project on a host.
#[derive(Clone)]
pub struct HostArtifactFs {
    access: Arc<dyn HostCommandAccess>,
    /// Where a file of this computer is read from, to be sent.
    disk: Arc<dyn Disk>,
    folder: String,
    root: String,
}

const POSIX: Platform = Platform::Linux;

impl HostArtifactFs {
    /// The artifacts of a project on a host, or another folder beside them.
    #[must_use]
    pub fn new(
        access: Arc<dyn HostCommandAccess>,
        disk: Arc<dyn Disk>,
        host_project_folder: &str,
        folder: Option<&str>,
    ) -> Self {
        let folder = folder.unwrap_or(ARTIFACTS_FOLDER).to_owned();
        let root = POSIX.join(&[host_project_folder, ".kangentic", &folder]);
        Self {
            access,
            disk,
            folder,
            root,
        }
    }

    fn guard(&self, target: &str) -> Result<()> {
        if is_inside_root(POSIX, &self.root, target) {
            return Ok(());
        }
        Err(transfer_failed(format!(
            "Refused a path outside the {} folder.",
            self.folder
        )))
    }

    async fn run(&self, operation: &str, paths: &[&str], what: &str) -> Result<Vec<String>> {
        let mut arguments = vec![operation, self.root.as_str()];
        arguments.extend(paths);
        let outcome = run_host_script(
            self.access.as_ref(),
            FOLDER_SCRIPT,
            "kangentic-artifacts",
            &arguments,
            what,
        )
        .await?;
        let HostScriptOutcome {
            lines,
            code,
            stderr,
        } = outcome;
        if let Some(failure) = lines.iter().find_map(|line| line.strip_prefix("error:")) {
            return Err(transfer_failed(format!(
                "The host could not {what}: {failure}."
            )));
        }
        if says(&lines, "refused") {
            return Err(transfer_failed(format!(
                "The host refused to {what}: the path is outside the project's artifacts folder or the host's home folder."
            )));
        }
        if code != Some(0) {
            let said = js::trim(&stderr);
            if !said.is_empty() {
                return Err(transfer_failed(said));
            }
            let code = code.map_or_else(|| "null".to_owned(), |code| code.to_string());
            return Err(transfer_failed(format!(
                "The host could not {what}: its shell exited with {code}."
            )));
        }
        if !says(&lines, "ok") && !says(&lines, "missing") {
            return Err(transfer_failed(format!(
                "The host did not finish when asked to {what}."
            )));
        }
        Ok(lines)
    }
}

struct HostFile {
    access: Arc<dyn HostCommandAccess>,
    path: String,
    root: String,
    size: u64,
}

#[async_trait]
impl ArtifactReadHandle for HostFile {
    fn size(&self) -> u64 {
        self.size
    }

    fn modified_ms(&self) -> Option<f64> {
        None
    }

    async fn read(&self, start: u64, length: u64) -> Result<Vec<u8>> {
        read_host_range(
            self.access.as_ref(),
            &self.path,
            start,
            length,
            Some(&self.root),
        )
        .await
        .map_err(|error| host_failed(&error))?
        .filter(|span| span.size == self.size)
        .map(|span| span.bytes)
        .ok_or_else(|| {
            let name = POSIX.basename(&self.path);
            transfer_failed(format!("{name} changed while it was being read."))
        })
    }
}

#[expect(clippy::expect_used, reason = "the pattern is a constant")]
static HASH_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^hash:([0-9]+):([0-9a-f]{64})?:([^\n\r\u{2028}\u{2029}]+)$")
        .expect("a constant pattern")
});

#[async_trait]
impl ArtifactFs for HostArtifactFs {
    fn location(&self) -> ValueLocation {
        ValueLocation::Host
    }

    fn root(&self) -> &str {
        &self.root
    }

    fn join(&self, parts: &[&str]) -> String {
        POSIX.join(parts)
    }

    async fn read_file(&self, file_path: &str, max_bytes: u64) -> Result<Option<Vec<u8>>> {
        self.guard(file_path)?;
        let read =
            read_host_bytes(self.access.as_ref(), file_path, max_bytes, Some(&self.root)).await;
        match read.map_err(|error| host_failed(&error))? {
            HostFileRead::Missing => Ok(None),
            HostFileRead::Bytes(bytes) => Ok(Some(bytes)),
            HostFileRead::TooLarge(size) => Err(transfer_failed(format!(
                "{} is {size} bytes, over the {max_bytes}-byte limit.",
                POSIX.basename(file_path)
            ))),
        }
    }

    async fn open_read(&self, file_path: &str) -> Result<Option<Arc<dyn ArtifactReadHandle>>> {
        self.guard(file_path)?;
        let probe = read_host_range(self.access.as_ref(), file_path, 0, 0, Some(&self.root)).await;
        let probe = probe.map_err(|error| host_failed(&error))?;
        Ok(probe.map(|probe| {
            Arc::new(HostFile {
                access: self.access.clone(),
                path: file_path.to_owned(),
                root: self.root.clone(),
                size: probe.size,
            }) as Arc<dyn ArtifactReadHandle>
        }))
    }

    async fn write_file(&self, file_path: &str, bytes: &[u8]) -> Result<()> {
        self.guard(file_path)?;
        write_host_bytes(
            self.access.as_ref(),
            file_path,
            bytes,
            None,
            Some(&self.root),
        )
        .await
        .map_err(|error| host_failed(&error))
    }

    async fn copy_in(&self, file_path: &str, source: &ArtifactCopySource) -> Result<u64> {
        self.guard(file_path)?;
        let access = self.access.as_ref();
        if source.place == ValueLocation::Host {
            return copy_host_file(
                access,
                &source.path,
                file_path,
                source.size,
                Some(&self.root),
            )
            .await
            .map_err(|error| host_failed(&error));
        }
        // The transfer knows its own error type, so the reason itself is given back here.
        let reason = || source.stop.as_ref().and_then(super::CopyStop::reason);
        let stopped = || reason().map(|reason| HostError::new(reason.to_string()));
        write_host_file_from(
            access,
            file_path,
            self.disk.clone(),
            &source.path,
            Some(&stopped),
            Some(&self.root),
            source
                .on_progress
                .as_deref()
                .map(|told| told as &(dyn Fn(u64, u64) + Send + Sync)),
        )
        .await
        .map_err(|error| reason().unwrap_or_else(|| host_failed(&error)))
    }

    async fn list_dir(&self, folder_path: &str) -> Result<Option<Vec<ArtifactDirEntry>>> {
        self.guard(folder_path)?;
        let lines = self
            .run("list", &[folder_path], "list an artifact folder")
            .await?;
        if says(&lines, "missing") {
            return Ok(None);
        }
        let entry = |line: &String| {
            let (name, is_directory) = match line.strip_prefix("dir:") {
                Some(name) => (name, true),
                None => (line.strip_prefix("file:")?, false),
            };
            Some(ArtifactDirEntry {
                name: name.to_owned(),
                is_directory,
            })
        };
        Ok(Some(lines.iter().filter_map(entry).collect()))
    }

    async fn tree_bytes(&self, folder_path: &str) -> Result<u64> {
        self.guard(folder_path)?;
        let lines = self
            .run("size", &[folder_path], "measure an artifact folder")
            .await?;
        let bytes = lines.iter().find_map(|line| line.strip_prefix("bytes:"));
        // Anything but digits is 0, a sign included.
        let is_whole = |text: &&str| text.bytes().all(|byte| byte.is_ascii_digit());
        Ok(bytes
            .filter(is_whole)
            .and_then(|text| text.parse().ok())
            .unwrap_or(0))
    }

    fn hashes_trees(&self) -> bool {
        true
    }

    async fn hash_tree(&self, folder_path: &str) -> Result<Option<Vec<ArtifactFileHash>>> {
        self.guard(folder_path)?;
        let lines = self
            .run("hash", &[folder_path], "hash an artifact folder")
            .await?;
        if says(&lines, "missing") {
            return Ok(None);
        }
        let file = |line: &String| {
            let found = HASH_LINE.captures(line)?;
            Some(ArtifactFileHash {
                path: found.get(3)?.as_str().to_owned(),
                size: found.get(1)?.as_str().parse().ok()?,
                hash: found.get(2).map(|hash| hash.as_str().to_owned()),
            })
        };
        Ok(Some(lines.iter().filter_map(file).collect()))
    }

    async fn rename_folder(&self, from_path: &str, to_path: &str) -> Result<()> {
        self.guard(from_path)?;
        self.guard(to_path)?;
        self.run("rename", &[from_path, to_path], "save an artifact version")
            .await?;
        Ok(())
    }

    async fn remove_tree(&self, folder_path: &str) -> Result<()> {
        self.guard(folder_path)?;
        self.run("remove", &[folder_path], "delete artifact files")
            .await?;
        Ok(())
    }
}
