//! `src/main/remote/host-git.ts`: a project's git, run on its host. An answer that did not come is always an
//! error, never an empty one.

use std::sync::{Arc, LazyLock};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::{SshRoot, is_under_local_root, local_path_to_host};
use kangentic_remote_link::protocol::messages::HostCommandRequest;
use kangentic_shared_domain::js::length;
use kangentic_shared_types::ProjectRemote;
use regex::Regex;

use crate::error::{HostError, Result};
use crate::host_transfer::{CommandAccessOf, HostCommandAccess, command};
use crate::script_answer::{ScriptFailure, from_base64, line_value, read_answer, says, whole_number};

mod scripts;
use scripts::{COUNT_SCRIPT, FILE_SCRIPT, FINGERPRINT_SCRIPT, OBJECT_SCRIPT, PULL_SCRIPT, RUN_SCRIPT};

const FIRST_CHUNK_BYTES: u64 = 96 * 1024;
const PULL_CHUNK_BYTES: u64 = 144 * 1024;
const MAX_OUTPUT_BYTES: u64 = 64 * 1024 * 1024;
const RUN_TIMEOUT_MS: f64 = 60_000.0;
const PULL_TIMEOUT_MS: f64 = 30_000.0;
const FINGERPRINT_TIMEOUT_MS: f64 = 30_000.0;
const COUNT_BATCH: usize = 100;

pub const REMOTE_GIT_UNAVAILABLE_ERROR_NAME: &str = "RemoteGitUnavailableError";

fn unavailable(message: impl Into<String>) -> HostError {
    HostError::named(REMOTE_GIT_UNAVAILABLE_ERROR_NAME, message)
}

/// How a git command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteGitResult {
    pub code: u64,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

/// A git object, by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteObject {
    Blob {
        object_id: String,
        bytes: Vec<u8>,
    },
    /// It is the one the caller has.
    Unchanged {
        object_id: String,
    },
    TooLarge {
        object_id: String,
        size: u64,
    },
    Missing,
}

/// A file in the working tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteWorkingFile {
    Bytes { bytes: Vec<u8>, mtime_ms: u64 },
    TooLarge { size: u64, mtime_ms: u64 },
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteLineCount {
    pub insertions: u64,
    pub binary: bool,
}

/// The git of one folder on a host.
#[derive(Clone)]
pub struct HostGit {
    pub access: Arc<dyn HostCommandAccess>,
    pub host_directory: String,
}

/// The value of a line that has to be a number. `what` finishes the sentence "The host did not say".
fn number(text: Option<&str>, what: &str) -> Result<u64> {
    text.and_then(whole_number)
        .ok_or_else(|| unavailable(format!("The host did not say {what}.")))
}

fn is_run_id(id: &str) -> bool {
    static RUN_ID: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new("^git-[0-9]+-[0-9]+$").ok());
    RUN_ID.as_ref().is_some_and(|pattern| pattern.is_match(id))
}

fn is_object_id(id: &str) -> bool {
    let is_digit = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    matches!(id.len(), 40 | 64) && id.bytes().all(is_digit)
}

impl HostGit {
    /// Runs a script in the folder. `what` finishes the sentence "The host could not".
    async fn ask(&self, script: &str, args: &[&str], timeout_ms: f64, what: &str) -> Result<Vec<String>> {
        let args = [&["-c", script, "kangentic-git"], args].concat();
        let request = HostCommandRequest {
            cwd: Some(self.host_directory.clone()),
            ..command("sh", &args, timeout_ms)
        };
        let result = self.access.run_command(request).await.map_err(|error| {
            if error.name() == REMOTE_GIT_UNAVAILABLE_ERROR_NAME {
                return error;
            }
            unavailable(error.message()).with_cause(error)
        })?;
        let answer = read_answer(result);
        let message = match answer.failure {
            None => return Ok(answer.lines),
            Some(ScriptFailure::NotRun(error)) => error,
            Some(ScriptFailure::TimedOut) => format!("Git on the host took too long to {what}."),
            Some(ScriptFailure::Said(failure)) => format!("The host could not {what}: {failure}"),
            Some(ScriptFailure::Exited { stderr, .. }) if !stderr.is_empty() => stderr,
            Some(ScriptFailure::Exited { code, .. }) => {
                format!("The host's shell exited with {code} while it tried to {what}.")
            }
        };
        Err(unavailable(message))
    }

    /// `git <args>`
    pub async fn run(&self, args: &[&str], timeout_ms: Option<f64>) -> Result<RemoteGitResult> {
        let first = FIRST_CHUNK_BYTES.to_string();
        let args = [&[first.as_str()], args].concat();
        let timeout_ms = timeout_ms.unwrap_or(RUN_TIMEOUT_MS);
        let lines = self.ask(RUN_SCRIPT, &args, timeout_ms, "run git").await?;
        let code = number(line_value(&lines, "code"), "how git ended")?;
        let stderr = from_base64(line_value(&lines, "err").unwrap_or_default());
        Ok(RemoteGitResult {
            code,
            stdout: self.collect(&lines).await?,
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
        })
    }

    /// A git object by a name such as `HEAD:src/a.ts`.
    pub async fn read_object(
        &self,
        object_name: &str,
        known_object_id: Option<&str>,
        max_bytes: u64,
    ) -> Result<RemoteObject> {
        if object_name.contains(['\r', '\n']) {
            return Ok(RemoteObject::Missing);
        }
        let (first, max) = (FIRST_CHUNK_BYTES.to_string(), max_bytes.to_string());
        let args = [&first, object_name, &max, known_object_id.unwrap_or_default()];
        let what = "read a file from git";
        let lines = self.ask(OBJECT_SCRIPT, &args, RUN_TIMEOUT_MS, what).await?;
        if says(&lines, "missing") {
            return Ok(RemoteObject::Missing);
        }
        let object_id = line_value(&lines, "oid").filter(|id| is_object_id(id));
        let object_id = object_id
            .ok_or_else(|| unavailable("The host did not name the object it read."))?
            .to_owned();
        if says(&lines, "unchanged") {
            return Ok(RemoteObject::Unchanged { object_id });
        }
        if let Some(size) = line_value(&lines, "toobig") {
            let size = number(Some(size), "how large the file is")?;
            return Ok(RemoteObject::TooLarge { object_id, size });
        }
        let bytes = self.collect(&lines).await?;
        Ok(RemoteObject::Blob { object_id, bytes })
    }

    /// A file in the working tree. One that leads out of the folder is missing.
    pub async fn read_working_file(&self, relative_path: &str, max_bytes: u64) -> Result<RemoteWorkingFile> {
        let (first, max) = (FIRST_CHUNK_BYTES.to_string(), max_bytes.to_string());
        let args = [&first, relative_path, &max];
        let lines = self
            .ask(FILE_SCRIPT, &args, RUN_TIMEOUT_MS, "read a file")
            .await?;
        if says(&lines, "missing") {
            return Ok(RemoteWorkingFile::Missing);
        }
        let changed = number(line_value(&lines, "mtime"), "when the file changed")?;
        let mtime_ms = changed.saturating_mul(1000);
        if let Some(size) = line_value(&lines, "toobig") {
            let size = number(Some(size), "how large the file is")?;
            return Ok(RemoteWorkingFile::TooLarge { size, mtime_ms });
        }
        let bytes = self.collect(&lines).await?;
        Ok(RemoteWorkingFile::Bytes { bytes, mtime_ms })
    }

    /// A text that changes when the checkout may have.
    pub async fn fingerprint(&self) -> Result<String> {
        let what = "check for changes";
        let lines = self
            .ask(FINGERPRINT_SCRIPT, &[], FINGERPRINT_TIMEOUT_MS, what)
            .await?;
        line_value(&lines, "fp")
            .filter(|fingerprint| !fingerprint.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| unavailable("The host did not say whether the checkout changed."))
    }

    /// The lines of each file, in the order asked.
    pub async fn count_untracked(&self, relative_paths: &[&str]) -> Result<Vec<RemoteLineCount>> {
        let mut counts = Vec::new();
        for batch in relative_paths.chunks(COUNT_BATCH) {
            let lines = self
                .ask(COUNT_SCRIPT, batch, RUN_TIMEOUT_MS, "count lines")
                .await?;
            let answers: Vec<_> = lines
                .iter()
                .filter_map(|line| line.strip_prefix("count:"))
                .collect();
            if answers.len() != batch.len() {
                return Err(unavailable(
                    "The host counted a different number of files than it was asked about.",
                ));
            }
            for (index, answer) in answers.into_iter().enumerate() {
                let mut parts = answer.split(':');
                if parts.next() != Some(&(index + 1).to_string()) {
                    return Err(unavailable(
                        "The host answered about a different file than it was asked about.",
                    ));
                }
                counts.push(RemoteLineCount {
                    insertions: number(parts.next(), "how many lines a file has")?,
                    binary: parts.next() == Some("1"),
                });
            }
        }
        Ok(counts)
    }

    /// The whole output, of which the lines hold the first piece.
    async fn collect(&self, lines: &[String]) -> Result<Vec<u8>> {
        let size = number(line_value(lines, "size"), "how much it printed")?;
        let head = from_base64(line_value(lines, "out").unwrap_or_default());
        if size <= FIRST_CHUNK_BYTES {
            if head.len() as u64 != size {
                return Err(unavailable("The host sent less than it said it printed."));
            }
            return Ok(head);
        }
        let id = line_value(lines, "id")
            .filter(|id| is_run_id(id))
            .ok_or_else(|| unavailable("The host did not name where it kept the output."))?;
        if size > MAX_OUTPUT_BYTES {
            // Reading nothing up to the end deletes the file on the host. When that fails, a later run does it.
            let _ = self.pull(id, size, 0, size).await;
            return Err(unavailable(format!(
                "The host's output was {size} bytes, more than Kangentic reads."
            )));
        }
        self.pull_rest(id, size, head).await
    }

    async fn pull(&self, id: &str, offset: u64, length: u64, size: u64) -> Result<Vec<String>> {
        let (offset, length, size) = (offset.to_string(), length.to_string(), size.to_string());
        let args = [id, &offset, &length, &size];
        self.ask(PULL_SCRIPT, &args, PULL_TIMEOUT_MS, "read the output")
            .await
    }

    async fn pull_rest(&self, id: &str, size: u64, mut output: Vec<u8>) -> Result<Vec<u8>> {
        let mut offset = output.len() as u64;
        if offset != FIRST_CHUNK_BYTES {
            return Err(unavailable("The host sent a short first piece of its output."));
        }
        while offset < size {
            let length = PULL_CHUNK_BYTES.min(size - offset);
            let lines = self.pull(id, offset, length, size).await?;
            let piece = from_base64(line_value(&lines, "out").unwrap_or_default());
            if piece.len() as u64 != length {
                return Err(unavailable("The host sent a short piece of its output."));
            }
            output.extend(piece);
            offset += length;
        }
        Ok(output)
    }
}

/// A project on a host, by its folder on this computer.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteProjectFolder {
    pub path: String,
    pub remote: ProjectRemote,
}

pub type ListRemoteProjects = Arc<dyn Fn() -> Vec<RemoteProjectFolder> + Send + Sync>;

/// `createRemoteGitResolver`: finds the git of a folder of this computer that stands in for one on a host.
#[derive(Clone)]
pub struct RemoteGitResolver {
    /// Every project on a host, hidden ones too.
    pub remote_projects: ListRemoteProjects,
    pub access: CommandAccessOf,
    pub platform: Platform,
}

impl RemoteGitResolver {
    /// `None` for a folder of a project on this computer.
    #[must_use]
    pub fn runner_for(&self, directory: &str) -> Option<HostGit> {
        let mut owner: Option<(Vec<SshRoot>, String)> = None;
        for RemoteProjectFolder { path, remote } in (self.remote_projects)() {
            let is_longer = owner
                .as_ref()
                .is_none_or(|(roots, _)| length(&path) > length(&roots[0].local));
            let roots = vec![SshRoot {
                local: path,
                host: remote.path,
            }];
            if is_longer && is_under_local_root(directory, &roots, self.platform) {
                owner = Some((roots, remote.host_id));
            }
        }
        let (roots, host_id) = owner?;
        Some(HostGit {
            access: (self.access)(&host_id),
            host_directory: local_path_to_host(directory, &roots, self.platform),
        })
    }
}

#[cfg(test)]
mod tests;
